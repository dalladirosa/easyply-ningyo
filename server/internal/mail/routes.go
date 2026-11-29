// Package mail manages connected Gmail inboxes and classifies new messages against the user's applications.
package mail

import (
	"context"
	"net/http"

	"github.com/dalladirosa/easyply-ningyo/server/internal/ai"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"github.com/dalladirosa/easyply-ningyo/server/internal/config"
	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/mail/gmail"
	"github.com/dalladirosa/easyply-ningyo/server/internal/secret"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
	"github.com/jackc/pgx/v5"
)

type Service struct {
	Events *events.Log
	Queue  *work.Queue
	Models *ai.Models
	Box    *secret.Box
	Config config.Config
	Google *gmail.Client
}

func (s *Service) Register(rt *httpx.Router, runner *work.Runner) {
	rt.Authed("GET /v1/integrations", s.integrations)
	rt.Authed("POST /v1/integrations/gmail/ticket", s.ticket)
	rt.Public("GET /v1/integrations/gmail/start", s.start)
	rt.Public("GET /v1/integrations/gmail/callback", s.callback)
	rt.Authed("PATCH /v1/integrations/{id}", s.setEnabled)
	rt.Authed("DELETE /v1/integrations/{id}", s.disconnect)
	rt.Authed("POST /v1/integrations/{id}/sync", s.syncNow)
	rt.Authed("GET /v1/emails", s.emails)
	rt.Authed("GET /v1/interviews", s.interviews)
	rt.Authed("GET /v1/notifications", s.notifications)
	rt.Authed("POST /v1/notifications/{id}/read", s.markRead)
	runner.Handle("sync_gmail", s.syncGmail)
	runner.Handle("email_classify:", s.classify)
}

func queryList[T any](ctx context.Context, q store.Querier, sql string, args ...any) ([]T, error) {
	rows, err := q.Query(ctx, sql, args...)
	if err != nil {
		return nil, err
	}
	return pgx.CollectRows(rows, pgx.RowToStructByName[T])
}

func (s *Service) integrations(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	items, err := queryList[apigen.Integration](r.Context(), s.Events.DB(), `
		SELECT id::text, 'gmail' AS provider, address, status, enabled,
		       COALESCE(to_char(last_synced_at AT TIME ZONE 'UTC','YYYY-MM-DD"T"HH24:MI:SS"Z"'),'') AS last_synced_at,
		       last_error
		FROM email_connections WHERE user_id=$1 ORDER BY created_at`, u.ID)
	if err != nil {
		return err
	}
	httpx.WriteJSON(w, 200, apigen.Integrations{Integrations: items})
	return nil
}

func (s *Service) emails(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	var filter *string
	if q := r.URL.Query(); q.Has("kind") {
		k := q.Get("kind")
		filter = &k
	}
	items, err := queryList[apigen.Email](r.Context(), s.Events.DB(), `
		SELECT e.id::text, e.sender, e.subject, e.snippet, e.received_at AT TIME ZONE 'UTC' AS received_at,
		       e.kind, e.match_score
		FROM emails e JOIN email_connections c ON c.id=e.connection_id
		WHERE c.user_id=$1 AND ($2::text IS NULL OR e.kind=$2)
		ORDER BY e.received_at DESC NULLS LAST LIMIT 50`, u.ID, filter)
	if err != nil {
		return err
	}
	httpx.WriteJSON(w, 200, apigen.Emails{Emails: items})
	return nil
}

func (s *Service) interviews(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	items, err := queryList[apigen.Interview](r.Context(), s.Events.DB(), `
		SELECT id::text, company, role, scheduled_at AT TIME ZONE 'UTC' AS scheduled_at, location
		FROM interviews WHERE user_id=$1 ORDER BY scheduled_at NULLS LAST, created_at DESC LIMIT 50`, u.ID)
	if err != nil {
		return err
	}
	httpx.WriteJSON(w, 200, apigen.Interviews{Interviews: items})
	return nil
}

func (s *Service) notifications(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	items, err := queryList[apigen.Notification](r.Context(), s.Events.DB(), `
		SELECT id::text, kind, title, body, priority, entity_kind, entity_id, read_at IS NULL AS unread
		FROM notifications WHERE user_id=$1 ORDER BY created_at DESC LIMIT 50`, u.ID)
	if err != nil {
		return err
	}
	httpx.WriteJSON(w, 200, apigen.Notifications{Notifications: items})
	return nil
}

func (s *Service) markRead(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	if _, err := s.Events.DB().Exec(r.Context(), `UPDATE notifications SET read_at=now() WHERE id=$1 AND user_id=$2`, r.PathValue("id"), u.ID); err != nil {
		return err
	}
	httpx.NoContent(w)
	return nil
}

func (s *Service) setEnabled(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	var body struct {
		Enabled *bool `json:"enabled"`
	}
	if err := httpx.DecodeJSON(r, &body); err != nil {
		return err
	}
	if body.Enabled == nil {
		return apperr.Invalid("enabled is required")
	}
	tag, err := s.Events.DB().Exec(r.Context(), `UPDATE email_connections SET enabled=$2 WHERE id=$1 AND user_id=$3`, r.PathValue("id"), *body.Enabled, u.ID)
	if err != nil {
		return err
	}
	if tag.RowsAffected() == 0 {
		return apperr.ErrNotFound
	}
	httpx.NoContent(w)
	return nil
}

func (s *Service) disconnect(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	var sealed []byte
	if err := s.Events.DB().QueryRow(r.Context(), `SELECT access FROM email_connections WHERE id=$1 AND user_id=$2`,
		r.PathValue("id"), u.ID).Scan(&sealed); err != nil {
		return err
	}
	if access, err := s.Box.Open(sealed); err == nil {
		_ = s.Google.Revoke(r.Context(), string(access))
	}
	if _, err := s.Events.DB().Exec(r.Context(), `DELETE FROM email_connections WHERE id=$1 AND user_id=$2`,
		r.PathValue("id"), u.ID); err != nil {
		return err
	}
	httpx.NoContent(w)
	return nil
}

func (s *Service) syncNow(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	id := r.PathValue("id")
	var owned bool
	if err := s.Events.DB().QueryRow(r.Context(), `SELECT EXISTS(SELECT 1 FROM email_connections WHERE id=$1 AND user_id=$2)`, id, u.ID).Scan(&owned); err != nil {
		return err
	}
	if !owned {
		return apperr.ErrNotFound
	}
	// No connection payload: the queue keeps one pending sync_gmail per user, and a sync
	// narrowed to one inbox would swallow the scheduled sync of the others.
	if _, err := s.Queue.Enqueue(r.Context(), s.Events.DB(), u.ID, "sync_gmail", nil); err != nil {
		return err
	}
	w.WriteHeader(http.StatusAccepted)
	return nil
}
