package work

import (
	"context"
	"log/slog"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"
)

// schedulerLock is the Postgres advisory lock that keeps one scheduler per database.
const schedulerLock = 4242

// Periodic is one recurring job: Kind is queued for each user Users selects, at most
// once per Every.
type Periodic struct {
	Kind  string
	Every time.Duration
	// Users selects the user ids this job runs for, as text. Empty means every user.
	Users string
}

// Scheduler queues periodic jobs when they fall due. Due times live in `schedules`, so a
// restart or a sleeping Mac runs each overdue job once, not once per missed tick. Jobs
// whose kind has no registered handler are skipped.
type Scheduler struct {
	db     *pgxpool.Pool
	q      *Queue
	runner *Runner
	log    *slog.Logger
	jobs   []Periodic
	tick   time.Duration
}

func NewScheduler(db *pgxpool.Pool, q *Queue, runner *Runner, log *slog.Logger, jobs []Periodic) *Scheduler {
	return &Scheduler{db: db, q: q, runner: runner, log: log, jobs: jobs, tick: time.Minute}
}

// Run holds the scheduler lock on a dedicated connection and ticks until ctx ends.
func (s *Scheduler) Run(ctx context.Context) error {
	conn, err := s.db.Acquire(ctx)
	if err != nil {
		return err
	}
	defer conn.Release()
	for {
		var got bool
		if err := conn.QueryRow(ctx, `SELECT pg_try_advisory_lock($1)`, schedulerLock).Scan(&got); err != nil {
			if ctx.Err() != nil {
				return nil
			}
			return err
		}
		if got {
			break
		}
		s.log.Info("another scheduler holds the lock; waiting")
		if !sleepCtx(ctx, s.tick) {
			return nil
		}
	}
	defer conn.Exec(context.WithoutCancel(ctx), `SELECT pg_advisory_unlock($1)`, schedulerLock) //nolint:errcheck

	for {
		if err := s.Tick(ctx); err != nil && ctx.Err() == nil {
			s.log.Warn("scheduler tick", "error", err)
		}
		if !sleepCtx(ctx, s.tick) {
			return nil
		}
	}
}

// Tick queues every job that is due now and moves its due time forward.
func (s *Scheduler) Tick(ctx context.Context) error {
	for _, j := range s.jobs {
		if !s.runner.Handles(j.Kind) {
			continue
		}
		if err := s.due(ctx, j); err != nil {
			return err
		}
	}
	return nil
}

// due queues j for every eligible user whose turn has come, in one transaction with the
// due-time update, so a crash can neither skip nor double a run.
func (s *Scheduler) due(ctx context.Context, j Periodic) error {
	users := j.Users
	if users == "" {
		users = `SELECT id::text FROM users`
	}
	tx, err := s.db.Begin(ctx)
	if err != nil {
		return err
	}
	defer tx.Rollback(ctx) //nolint:errcheck
	// A new user's job runs now and is next due a period later; due rows advance the same way.
	rows, err := tx.Query(ctx, `
		WITH eligible AS (`+users+`),
		seeded AS (
		    INSERT INTO schedules (user_id, purpose, next_due)
		    SELECT e.id::uuid, $1, now() + $2::interval FROM eligible e
		    ON CONFLICT (user_id, purpose) DO NOTHING
		    RETURNING user_id
		),
		advanced AS (
		    UPDATE schedules s SET next_due = now() + $2::interval
		    FROM eligible e
		    WHERE s.user_id = e.id::uuid AND s.purpose = $1 AND s.next_due <= now()
		    RETURNING s.user_id
		)
		SELECT user_id::text FROM seeded UNION SELECT user_id::text FROM advanced`,
		j.Kind, j.Every.String())
	if err != nil {
		return err
	}
	due, err := pgx.CollectRows(rows, pgx.RowTo[string])
	if err != nil {
		return err
	}
	for _, user := range due {
		if _, err := s.q.Enqueue(ctx, tx, user, j.Kind, nil); err != nil {
			return err
		}
	}
	return tx.Commit(ctx)
}

func sleepCtx(ctx context.Context, d time.Duration) bool {
	t := time.NewTimer(d)
	defer t.Stop()
	select {
	case <-ctx.Done():
		return false
	case <-t.C:
		return true
	}
}
