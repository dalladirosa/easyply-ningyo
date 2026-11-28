// Package snapshot reads the island's board, pipeline, agent, and pending approvals.
package snapshot

import (
	"context"
	"net/http"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/jobs"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
)

// read loads the cursor and all views from one database snapshot so an event arriving
// during the read can be replayed after the returned cursor without a gap.
func read(ctx context.Context, db *pgxpool.Pool, user string) (apigen.IslandSnapshot, error) {
	var s apigen.IslandSnapshot
	tx, err := db.BeginTx(ctx, pgx.TxOptions{IsoLevel: pgx.RepeatableRead, AccessMode: pgx.ReadOnly})
	if err != nil {
		return s, err
	}
	defer tx.Rollback(ctx)
	var tz string
	err = tx.QueryRow(ctx, `SELECT tz,(SELECT COALESCE(max(seq),0) FROM events WHERE user_id=$1) FROM users WHERE id=$1`, user).Scan(&tz, &s.Seq)
	if err != nil {
		return s, err
	}
	s.Agent, err = agentSummary(ctx, tx, user)
	if err != nil {
		return s, err
	}
	s.Applications, err = jobs.ListApplications(ctx, tx, user, 50)
	if err != nil {
		return s, err
	}
	s.Activity, err = activity(ctx, tx, user)
	if err != nil {
		return s, err
	}
	if len(s.Activity) > 0 {
		s.Latest = &s.Activity[0]
	}
	s.Approvals, err = pending(ctx, tx, user)
	if err != nil {
		return s, err
	}
	err = tx.QueryRow(ctx, `SELECT count(*) FILTER (WHERE status IN ('discovered','evaluated','shortlisted') AND created_at AT TIME ZONE $2 >= (now() AT TIME ZONE $2)::date),
	count(*) FILTER (WHERE status='submitted' AND updated_at AT TIME ZONE $2 >= (now() AT TIME ZONE $2)::date),
	(SELECT count(*) FROM approvals WHERE user_id=$1 AND state='pending'),
	count(*) FILTER (WHERE status IN ('submitted','unconfirmed')),count(*) FILTER (WHERE status='assessment'),
	count(*) FILTER (WHERE status='interview'),count(*) FILTER (WHERE status='offer'),count(submitted_at),
	count(submitted_at) FILTER (WHERE status IN ('assessment','interview','offer','rejected'))
	FROM applications WHERE user_id=$1`, user, tz).Scan(&s.Today.Discovered, &s.Today.SubmittedConfirmed, &s.Today.ApprovalsPending, &s.Pipeline.Applied, &s.Pipeline.Assessment, &s.Pipeline.Interview, &s.Pipeline.Offer, &s.Pipeline.Sent, &s.Pipeline.Responded)
	if err != nil {
		return s, err
	}
	const days = 28
	rows, err := tx.Query(ctx, `SELECT (now() AT TIME ZONE $2)::date - (submitted_at AT TIME ZONE $2)::date AS ago, count(*) FROM applications
	WHERE user_id=$1 AND (submitted_at AT TIME ZONE $2)::date BETWEEN (now() AT TIME ZONE $2)::date - ($3::int-1) AND (now() AT TIME ZONE $2)::date GROUP BY 1`, user, tz, days)
	if err != nil {
		return s, err
	}
	s.Pipeline.Momentum = make([]uint32, days)
	var ago int
	var count uint32
	_, err = pgx.ForEachRow(rows, []any{&ago, &count}, func() error { s.Pipeline.Momentum[days-1-ago] = count; return nil })
	if err != nil {
		return s, err
	}
	s.GeneratedAt = time.Now().UTC()
	return s, tx.Commit(ctx)
}

func activity(ctx context.Context, q store.Querier, user string) ([]apigen.ActivityItem, error) {
	rows, err := q.Query(ctx, `SELECT seq,created_at,kind,CASE WHEN jsonb_typeof(payload->'message')='string' THEN payload->>'message' ELSE kind END,
	CASE WHEN entity_kind='application' AND entity_id ~* '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$' THEN entity_id END
	FROM events WHERE user_id=$1 ORDER BY seq DESC LIMIT 20`, user)
	if err != nil {
		return nil, err
	}
	return pgx.CollectRows(rows, func(r pgx.CollectableRow) (apigen.ActivityItem, error) {
		var a apigen.ActivityItem
		err := r.Scan(&a.ID, &a.At, &a.Kind, &a.Message, &a.ApplicationID)
		return a, err
	})
}

func pending(ctx context.Context, q store.Querier, user string) ([]apigen.ApprovalSummary, error) {
	rows, err := q.Query(ctx, `SELECT p.id::text,a.id::text,COALESCE(j.company,''),COALESCE(j.title,''),p.question,p.proposed,p.answer_source,p.risk,p.explanation,p.expires_at,
	CASE WHEN p.kind='screening_answer' THEN concat('fill:',a.id,':',p.field)
	WHEN p.kind='submit_application' THEN concat('submit:',a.id,':v',(SELECT max(version) FROM packages WHERE application_id=a.id)) ELSE p.kind END
	FROM approvals p LEFT JOIN applications a ON a.id=p.application_id AND a.user_id=p.user_id LEFT JOIN jobs j ON j.id=a.job_id
	WHERE p.user_id=$1 AND p.state='pending' ORDER BY p.created_at,p.id LIMIT 50`, user)
	if err != nil {
		return nil, err
	}
	return pgx.CollectRows(rows, func(r pgx.CollectableRow) (apigen.ApprovalSummary, error) {
		var a apigen.ApprovalSummary
		err := r.Scan(&a.ID, &a.ApplicationID, &a.Company, &a.Role, &a.Question, &a.ProposedAnswer, &a.AnswerSource, &a.Risk, &a.Explanation, &a.Deadline, &a.AllowedNextAction)
		return a, err
	})
}

func (s service) get(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	snap, err := read(r.Context(), s.db, u.ID)
	if err == nil {
		httpx.WriteJSON(w, 200, snap)
	}
	return err
}
