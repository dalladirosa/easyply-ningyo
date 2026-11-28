package mail

import (
	"context"
	"encoding/json"
	"errors"
	"time"

	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/mail/gmail"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
	"github.com/jackc/pgx/v5"
)

type connection struct {
	ID              string
	Access, Refresh []byte
	ExpiresAt       time.Time
}

// syncGmail services all enabled connections unless manually queued for a single connection.
// A broken mailbox records its own error without blocking the user's other mailboxes.
func (s *Service) syncGmail(ctx context.Context, t *work.Task) error {
	var target struct {
		Connection *string `json:"connection"`
	}
	if len(t.Payload) > 0 {
		if err := json.Unmarshal(t.Payload, &target); err != nil {
			return err
		}
	}
	conns, err := queryList[connection](ctx, s.Events.DB(), `
		SELECT id::text, access, refresh, expires_at FROM email_connections
		WHERE user_id=$1 AND enabled AND ($2::uuid IS NULL OR id=$2)`, t.UserID, target.Connection)
	if err != nil {
		return err
	}
	for _, c := range conns {
		if err := s.syncConnection(ctx, t.UserID, c); err != nil {
			if err := s.recordSyncError(ctx, t.UserID, c, err); err != nil {
				return err
			}
		}
	}
	return nil
}

func (s *Service) recordSyncError(ctx context.Context, user string, c connection, cause error) error {
	if !errors.Is(cause, gmail.ErrInvalidGrant) {
		_, err := s.Events.DB().Exec(ctx, `UPDATE email_connections SET last_error=$1 WHERE id=$2 AND user_id=$3`, cause.Error(), c.ID, user)
		return err
	}
	err := store.InTx(ctx, s.Events.DB(), func(tx pgx.Tx) error {
		// A delayed failure for an old grant must not invalidate a subsequent reconnect.
		tag, err := tx.Exec(ctx, `
			UPDATE email_connections SET last_error=$1, status='reconnect_required'
			WHERE id=$2 AND user_id=$3 AND refresh=$4 AND status<>'reconnect_required'`,
			cause.Error(), c.ID, user, c.Refresh)
		if err != nil || tag.RowsAffected() == 0 {
			return err
		}
		_, err = events.Append(ctx, tx, user, "integration.reconnect_required", "email_connection", c.ID, map[string]string{"message": "Reconnect Gmail (test-app refresh tokens expire weekly)"})
		return err
	})
	if err == nil {
		s.Events.Bus().Notify(user)
	}
	return err
}

func (s *Service) syncConnection(ctx context.Context, user string, c connection) error {
	plain, err := s.Box.Open(c.Access)
	if err != nil {
		return errors.New("unreadable token")
	}
	access := string(plain)
	if c.ExpiresAt.Before(time.Now().Add(5 * time.Minute)) {
		refresh, err := s.Box.Open(c.Refresh)
		if err != nil {
			return errors.New("unreadable token")
		}
		tokens, err := s.Google.Refresh(ctx, string(refresh))
		if err != nil {
			return err
		}
		access = tokens.Access
		var rotated []byte
		if tokens.Refresh != "" {
			rotated = s.Box.Seal([]byte(tokens.Refresh))
		}
		tag, err := s.Events.DB().Exec(ctx, `
			UPDATE email_connections SET access=$1, refresh=COALESCE($2,refresh),
			       expires_at=now() + $3 * interval '1 second'
			WHERE id=$4 AND refresh=$5 AND access=$6`,
			s.Box.Seal([]byte(access)), rotated, max(60, tokens.ExpiresIn), c.ID, c.Refresh, c.Access)
		if err != nil || tag.RowsAffected() == 0 {
			return err
		}
	}
	ids, history, err := s.Google.List(ctx, access)
	if err != nil {
		return err
	}
	for _, id := range ids {
		var known bool
		if err := s.Events.DB().QueryRow(ctx, `SELECT EXISTS(SELECT 1 FROM emails WHERE connection_id=$1 AND external_id=$2)`, c.ID, id).Scan(&known); err != nil {
			return err
		}
		if known {
			continue
		}
		msg, err := s.Google.Fetch(ctx, access, id)
		if err != nil {
			return err
		}
		if err = s.storeMessage(ctx, user, c.ID, msg); err != nil {
			return err
		}
	}
	_, err = s.Events.DB().Exec(ctx, `UPDATE email_connections SET last_synced_at=now(),last_error=NULL,history_id=COALESCE($2,history_id) WHERE id=$1`, c.ID, history)
	return err
}

// storeMessage commits the email with its classification task. Concurrent syncs cannot queue duplicate work.
func (s *Service) storeMessage(ctx context.Context, user, conn string, m gmail.Message) error {
	err := store.InTx(ctx, s.Events.DB(), func(tx pgx.Tx) error {
		var id string
		err := tx.QueryRow(ctx, `
			INSERT INTO emails (connection_id, external_id, thread_id, sender, subject, snippet, body, received_at)
			VALUES ($1,$2,$3,$4,$5,$6,$7,$8)
			ON CONFLICT (connection_id, external_id) DO NOTHING RETURNING id::text`,
			conn, m.ExternalID, m.ThreadID, m.Sender, m.Subject, m.Snippet, m.Body, m.ReceivedAt).Scan(&id)
		if errors.Is(err, pgx.ErrNoRows) {
			return nil
		}
		if err != nil {
			return err
		}
		_, err = s.Queue.Enqueue(ctx, tx, user, "email_classify:"+id, map[string]string{"email": id})
		return err
	})
	if err == nil {
		s.Queue.Wake()
	}
	return err
}
