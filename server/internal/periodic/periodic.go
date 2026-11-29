// Package periodic implements the recurring maintenance jobs registered by the scheduler.
package periodic

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"

	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/notify"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
	"github.com/jackc/pgx/v5"
)

type maintenance struct {
	log   *events.Log
	fxURL string
}

func Register(log *events.Log, r *work.Runner) {
	m := maintenance{log: log, fxURL: "https://www.ecb.europa.eu/stats/eurofxref/eurofxref-daily.xml"}
	r.Handle("deadline_reminders", m.deadlines)
	r.Handle("refresh_fx", m.refreshFX)
	r.Handle("retention_sweep", m.retention)
	r.Handle("daily_report", m.dailyReport)
}

// userNotifications serializes the check-and-insert for a user's daily notifications across leases.
func (m maintenance) userNotifications(ctx context.Context, user string, fn func(pgx.Tx) error) error {
	err := store.InTx(ctx, m.log.DB(), func(tx pgx.Tx) error {
		if _, err := tx.Exec(ctx, `SELECT id FROM users WHERE id=$1 FOR NO KEY UPDATE`, user); err != nil {
			return err
		}
		return fn(tx)
	})
	if err == nil {
		m.log.Bus().Notify(user)
	}
	return err
}

// deadlines uses the durable reminder event as its per-approval, rolling 24-hour dedupe key.
func (m maintenance) deadlines(ctx context.Context, t *work.Task) error {
	user := t.UserID
	return m.userNotifications(ctx, user, func(tx pgx.Tx) error {
		rows, err := tx.Query(ctx, `
			SELECT a.id::text, a.question FROM approvals a
			WHERE a.user_id=$1 AND a.state='pending' AND a.expires_at < now() + interval '24 hours'
			  AND NOT EXISTS (
				SELECT 1 FROM events e WHERE e.user_id=$1 AND e.kind='deadline.reminder'
				  AND e.entity_id=a.id::text AND e.created_at > now() - interval '24 hours'
			  )`, user)
		if err != nil {
			return err
		}
		type approval struct{ ID, Question string }
		approvals, err := pgx.CollectRows(rows, pgx.RowToStructByPos[approval])
		if err != nil {
			return err
		}
		for _, a := range approvals {
			if _, err := notify.Append(ctx, tx, user, notify.Notification{Kind: "deadline_reminder", Title: "Approval expires soon", Body: a.Question, Priority: 1, EntityKind: "approval", EntityID: a.ID}); err != nil {
				return err
			}
			if _, err := events.Append(ctx, tx, user, "deadline.reminder", "approval", a.ID, nil); err != nil {
				return err
			}
		}
		return nil
	})
}

// dailyReport counts the calendar day between two local midnights (not a fixed 24 hours).
// A retry on that day must not deliver the same report twice.
func (m maintenance) dailyReport(ctx context.Context, t *work.Task) error {
	user := t.UserID
	return m.userNotifications(ctx, user, func(tx pgx.Tx) error {
		var discovered, submitted, pending int64
		var seen bool
		err := tx.QueryRow(ctx, `
			WITH local AS (SELECT tz, (now() AT TIME ZONE tz)::date AS today FROM users WHERE id=$1),
			bounds AS (
				SELECT today::timestamp AT TIME ZONE tz AS lo, (today+1)::timestamp AT TIME ZONE tz AS hi
				FROM local
			)
			SELECT
				(SELECT count(*) FROM applications WHERE user_id=$1 AND created_at>=lo AND created_at<hi),
				(SELECT count(*) FROM applications WHERE user_id=$1 AND status='submitted' AND submitted_at>=lo AND submitted_at<hi),
				(SELECT count(*) FROM approvals WHERE user_id=$1 AND state='pending'),
				EXISTS(SELECT 1 FROM notifications WHERE user_id=$1 AND kind='daily_report' AND created_at>=lo AND created_at<hi)
			FROM bounds`, user).Scan(&discovered, &submitted, &pending, &seen)
		if err != nil || seen {
			return err
		}
		_, err = notify.Append(ctx, tx, user, notify.Notification{Kind: "daily_report", Title: "Daily report", Body: fmt.Sprintf("%d discovered · %d submitted · %d approvals pending", discovered, submitted, pending)})
		return err
	})
}

func (m maintenance) retention(ctx context.Context, t *work.Task) error {
	user := t.UserID
	return store.InTx(ctx, m.log.DB(), func(tx pgx.Tx) error {
		var policy map[string]json.RawMessage
		err := tx.QueryRow(ctx, `SELECT policy FROM preferences WHERE user_id=$1`, user).Scan(&policy)
		if err != nil && !errors.Is(err, pgx.ErrNoRows) {
			return err
		}
		days := func(field string, fallback int64) int64 {
			var n *int64
			if json.Unmarshal(policy[field], &n) == nil && n != nil {
				return *n
			}
			return fallback
		}
		eventsDays := days("retention_events_days", 90)
		emailDays := days("retention_email_days", 365)
		if _, err := tx.Exec(ctx, `DELETE FROM events WHERE user_id=$1 AND created_at<now()-$2*interval '1 day'`, user, eventsDays); err != nil {
			return err
		}
		if _, err := tx.Exec(ctx, `DELETE FROM notifications WHERE user_id=$1 AND created_at<now()-$2*interval '1 day'`, user, eventsDays); err != nil {
			return err
		}
		_, err = tx.Exec(ctx, `DELETE FROM emails e USING email_connections c WHERE e.connection_id=c.id AND c.user_id=$1 AND e.created_at<now()-$2*interval '1 day'`, user, emailDays)
		return err
	})
}
