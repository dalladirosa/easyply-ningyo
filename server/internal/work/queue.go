// Package work runs background tasks: a lease-based queue in Postgres, a pool of workers
// that execute handlers by task kind, and a scheduler for periodic jobs.
//
// Kinds carry their subject ("evaluate:<application>", "fetch_job:<job>") because the
// queue keeps one pending row per (user, kind): queuing the same work twice is a no-op,
// while work on different subjects never collapses into one row.
package work

import (
	"context"
	"encoding/json"
	"errors"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
)

const lease = 5 * time.Minute

// ErrLeaseLost means another worker took the task over after this one's lease expired.
var ErrLeaseLost = errors.New("task lease lost")

// Task is one claimed row.
type Task struct {
	ID          string
	UserID      string
	Kind        string
	Payload     json.RawMessage
	Attempts    int
	MaxAttempts int
	leaseToken  string
}

// Queue is the task table plus a wake signal for idle workers.
type Queue struct {
	db   *pgxpool.Pool
	wake chan struct{}
}

func NewQueue(db *pgxpool.Pool) *Queue {
	return &Queue{db: db, wake: make(chan struct{}, 1)}
}

// Enqueue queues kind for user with q (the pool or a transaction). A pending row for the
// same (user, kind) is kept, with its run time moved earlier if needed. Returns the row id.
func (qu *Queue) Enqueue(ctx context.Context, q store.Querier, user, kind string, payload any) (string, error) {
	if payload == nil {
		payload = map[string]any{}
	}
	body, err := json.Marshal(payload)
	if err != nil {
		return "", err
	}
	var id string
	err = q.QueryRow(ctx,
		`INSERT INTO task_queue (user_id, kind, payload) VALUES ($1, $2, $3)
		 ON CONFLICT (user_id, kind) WHERE status = 'pending'
		 DO UPDATE SET run_after = LEAST(task_queue.run_after, EXCLUDED.run_after), updated_at = now()
		 RETURNING id::text`, user, kind, body).Scan(&id)
	if err == nil {
		qu.Wake()
	}
	return id, err
}

// Wake tells an idle worker to look for work now.
func (qu *Queue) Wake() {
	select {
	case qu.wake <- struct{}{}:
	default:
	}
}

// claim takes the oldest due task, or a running one whose lease expired, in one
// statement: the row is locked, leased and given a fresh token atomically. A task whose
// expired lease used its last attempt is parked as dead instead of running again.
func (qu *Queue) claim(ctx context.Context) (*Task, error) {
	if _, err := qu.db.Exec(ctx,
		`UPDATE task_queue SET status = 'dead', error = 'lease expired on the last attempt',
		        lease_until = NULL, lease_token = NULL, updated_at = now()
		 WHERE status = 'running' AND lease_until < now() AND attempts >= max_attempts`); err != nil {
		return nil, err
	}
	var t Task
	err := qu.db.QueryRow(ctx,
		`UPDATE task_queue SET status = 'running', attempts = attempts + 1,
		        lease_until = now() + $1::interval, lease_token = gen_random_uuid(), updated_at = now()
		 WHERE id = (
		     SELECT id FROM task_queue
		     WHERE (status = 'pending' AND run_after <= now()) OR (status = 'running' AND lease_until < now())
		     ORDER BY run_after, created_at LIMIT 1
		     FOR UPDATE SKIP LOCKED)
		 RETURNING id::text, user_id::text, kind, payload, attempts, max_attempts, lease_token::text`,
		lease.String()).Scan(&t.ID, &t.UserID, &t.Kind, &t.Payload, &t.Attempts, &t.MaxAttempts, &t.leaseToken)
	if errors.Is(err, pgx.ErrNoRows) {
		return nil, nil
	}
	if err != nil {
		return nil, err
	}
	return &t, nil
}

// renew extends the lease while the task still holds it.
func (qu *Queue) renew(ctx context.Context, t *Task) error {
	return qu.leased(ctx, t,
		`UPDATE task_queue SET lease_until = now() + $3::interval, updated_at = now()
		 WHERE id = $1 AND lease_token = $2 AND status = 'running'`, lease.String())
}

func (qu *Queue) finish(ctx context.Context, t *Task) error {
	return qu.leased(ctx, t,
		`UPDATE task_queue SET status = 'done', lease_until = NULL, lease_token = NULL, updated_at = now()
		 WHERE id = $1 AND lease_token = $2`)
}

// fail retries with exponential backoff (2, 4, ... 64 minutes) and parks the task as
// dead after max_attempts.
func (qu *Queue) fail(ctx context.Context, t *Task, cause error) error {
	status := "pending"
	if t.Attempts >= t.MaxAttempts {
		status = "dead"
	}
	backoff := time.Duration(1<<min(max(t.Attempts, 0), 6)) * time.Minute
	return qu.leased(ctx, t,
		`UPDATE task_queue SET status = $3, error = $4, lease_until = NULL, lease_token = NULL,
		        run_after = CASE WHEN $3 = 'pending' THEN now() + $5::interval ELSE run_after END,
		        updated_at = now()
		 WHERE id = $1 AND lease_token = $2`, status, cause.Error(), backoff.String())
}

// release hands a task back untouched (shutdown): pending again, the attempt not counted.
func (qu *Queue) release(ctx context.Context, t *Task) error {
	return qu.leased(ctx, t,
		`UPDATE task_queue SET status = 'pending', attempts = GREATEST(attempts - 1, 0),
		        lease_until = NULL, lease_token = NULL, updated_at = now()
		 WHERE id = $1 AND lease_token = $2`)
}

func (qu *Queue) leased(ctx context.Context, t *Task, sql string, args ...any) error {
	tag, err := qu.db.Exec(ctx, sql, append([]any{t.ID, t.leaseToken}, args...)...)
	if err != nil {
		return err
	}
	if tag.RowsAffected() == 0 {
		return ErrLeaseLost
	}
	return nil
}

// prune deletes finished and dead rows older than a day.
func (qu *Queue) prune(ctx context.Context) error {
	_, err := qu.db.Exec(ctx,
		`DELETE FROM task_queue WHERE status IN ('done', 'dead') AND updated_at < now() - interval '24 hours'`)
	return err
}

// RunningKinds lists the kinds running for user (the snapshot's busy signal).
func (qu *Queue) RunningKinds(ctx context.Context, user string) ([]string, error) {
	rows, err := qu.db.Query(ctx, `SELECT kind FROM task_queue WHERE user_id = $1 AND status = 'running'`, user)
	if err != nil {
		return nil, err
	}
	return pgx.CollectRows(rows, pgx.RowTo[string])
}
