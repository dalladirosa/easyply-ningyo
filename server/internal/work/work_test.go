package work

import (
	"context"
	"errors"
	"io"
	"log/slog"
	"sync"
	"sync/atomic"
	"testing"
	"time"

	"github.com/dalladirosa/easyply-ningyo/server/internal/store/storetest"
)

var quiet = slog.New(slog.NewTextHandler(io.Discard, nil))

func TestEnqueueKeepsOnePendingRowPerKind(t *testing.T) {
	db := storetest.New(t)
	q, user, ctx := NewQueue(db), storetest.User(t, db), context.Background()

	a, _ := q.Enqueue(ctx, db, user, "evaluate:app-1", nil)
	b, _ := q.Enqueue(ctx, db, user, "evaluate:app-1", nil)
	c, _ := q.Enqueue(ctx, db, user, "evaluate:app-2", nil)
	if a != b || a == c {
		t.Fatalf("same kind must reuse the row, another subject must not: %s %s %s", a, b, c)
	}
}

// Many workers claiming at once never take the same task twice.
func TestConcurrentClaimsAreExclusive(t *testing.T) {
	db := storetest.New(t)
	q, user, ctx := NewQueue(db), storetest.User(t, db), context.Background()
	const n = 40
	for i := range n {
		if _, err := q.Enqueue(ctx, db, user, "probe:"+string(rune('a'+i%26))+string(rune('a'+i/26)), nil); err != nil {
			t.Fatal(err)
		}
	}
	var mu sync.Mutex
	seen := map[string]int{}
	var wg sync.WaitGroup
	for range 8 {
		wg.Go(func() {
			for {
				task, err := q.claim(ctx)
				if err != nil {
					t.Error(err)
					return
				}
				if task == nil {
					return
				}
				mu.Lock()
				seen[task.ID]++
				mu.Unlock()
			}
		})
	}
	wg.Wait()
	if len(seen) != n {
		t.Fatalf("claimed %d distinct tasks, want %d", len(seen), n)
	}
	for id, times := range seen {
		if times != 1 {
			t.Fatalf("task %s claimed %d times", id, times)
		}
	}
}

// A worker whose lease expired cannot finish over the worker that took the task over.
func TestExpiredLeaseIsReclaimedAndOldTokenRejected(t *testing.T) {
	db := storetest.New(t)
	q, user, ctx := NewQueue(db), storetest.User(t, db), context.Background()
	q.Enqueue(ctx, db, user, "probe", nil)

	first, _ := q.claim(ctx)
	if again, _ := q.claim(ctx); again != nil {
		t.Fatal("a leased task was claimed again before its lease expired")
	}
	expire(t, q, first.ID)
	second, _ := q.claim(ctx)
	if second == nil || second.ID != first.ID || second.Attempts != 2 {
		t.Fatalf("expired task not reclaimed: %+v", second)
	}
	if err := q.finish(ctx, first); !errors.Is(err, ErrLeaseLost) {
		t.Fatalf("stale worker finished: %v", err)
	}
	if err := q.finish(ctx, second); err != nil {
		t.Fatalf("current holder could not finish: %v", err)
	}
}

func TestExpiryOnLastAttemptParksTaskAsDead(t *testing.T) {
	db := storetest.New(t)
	q, user, ctx := NewQueue(db), storetest.User(t, db), context.Background()
	q.Enqueue(ctx, db, user, "probe", nil)
	db.Exec(ctx, `UPDATE task_queue SET max_attempts = 1`)
	task, _ := q.claim(ctx)
	expire(t, q, task.ID)
	if again, _ := q.claim(ctx); again != nil {
		t.Fatalf("task past its attempts ran again: %+v", again)
	}
	if status(t, q, task.ID) != "dead" {
		t.Fatalf("status %q, want dead", status(t, q, task.ID))
	}
}

func TestFailBacksOffThenDies(t *testing.T) {
	db := storetest.New(t)
	q, user, ctx := NewQueue(db), storetest.User(t, db), context.Background()
	q.Enqueue(ctx, db, user, "probe", nil)
	db.Exec(ctx, `UPDATE task_queue SET max_attempts = 2`)

	task, _ := q.claim(ctx)
	q.fail(ctx, task, errors.New("boom"))
	if next, _ := q.claim(ctx); next != nil {
		t.Fatal("failed task ran again before its backoff")
	}
	db.Exec(ctx, `UPDATE task_queue SET run_after = now()`)
	task, _ = q.claim(ctx)
	q.fail(ctx, task, errors.New("boom"))
	if status(t, q, task.ID) != "dead" {
		t.Fatalf("status %q after last attempt, want dead", status(t, q, task.ID))
	}
}

// The runner executes, retries failures, and hands tasks back on shutdown.
func TestRunnerRunsHandlersByKindPrefix(t *testing.T) {
	db := storetest.New(t)
	q, user := NewQueue(db), storetest.User(t, db)
	r := NewRunner(q, quiet, 2)
	var ran atomic.Int32
	r.Handle("evaluate:", func(ctx context.Context, task *Task) error {
		ran.Add(1)
		return nil
	})
	ctx, cancel := context.WithCancel(context.Background())
	done := make(chan struct{})
	go func() { r.Run(ctx); close(done) }()
	defer func() { cancel(); <-done }()

	id, _ := q.Enqueue(ctx, db, user, "evaluate:app-9", nil)
	waitUntil(t, func() bool { return status(t, q, id) == "done" })
	if ran.Load() != 1 {
		t.Fatalf("handler ran %d times", ran.Load())
	}
}

func TestShutdownReleasesInFlightTask(t *testing.T) {
	db := storetest.New(t)
	q, user := NewQueue(db), storetest.User(t, db)
	r := NewRunner(q, quiet, 1)
	started := make(chan struct{})
	r.Handle("slow", func(ctx context.Context, task *Task) error {
		close(started)
		<-ctx.Done()
		return ctx.Err()
	})
	ctx, cancel := context.WithCancel(context.Background())
	done := make(chan struct{})
	go func() { r.Run(ctx); close(done) }()
	id, _ := q.Enqueue(ctx, db, user, "slow", nil)
	<-started
	cancel()
	<-done
	var st string
	var attempts int
	db.QueryRow(context.Background(), `SELECT status, attempts FROM task_queue WHERE id = $1`, id).Scan(&st, &attempts)
	if st != "pending" || attempts != 0 {
		t.Fatalf("after shutdown: status %q attempts %d, want pending 0", st, attempts)
	}
}

// A job runs once per period, also across restarts, and only when a handler exists.
func TestSchedulerQueuesOncePerPeriod(t *testing.T) {
	db := storetest.New(t)
	q, ctx := NewQueue(db), context.Background()
	user := storetest.User(t, db)
	r := NewRunner(q, quiet, 1)
	r.Handle("daily_report", func(context.Context, *Task) error { return nil })
	jobs := []Periodic{{Kind: "daily_report", Every: time.Hour}, {Kind: "unhandled", Every: time.Hour}}

	for range 3 { // three ticks, then a "restart" with a fresh scheduler
		NewScheduler(db, q, r, quiet, jobs).Tick(ctx)
	}
	NewScheduler(db, q, r, quiet, jobs).Tick(ctx)
	if n := count(t, q, user, "daily_report"); n != 1 {
		t.Fatalf("daily_report queued %d times, want 1", n)
	}
	if n := count(t, q, user, "unhandled"); n != 0 {
		t.Fatal("a job without a handler was queued")
	}

	// Once due again (the Mac slept through several periods), it runs exactly once more.
	db.Exec(ctx, `UPDATE task_queue SET status = 'done'`)
	db.Exec(ctx, `UPDATE schedules SET next_due = now() - interval '5 hours'`)
	NewScheduler(db, q, r, quiet, jobs).Tick(ctx)
	NewScheduler(db, q, r, quiet, jobs).Tick(ctx)
	if n := count(t, q, user, "daily_report"); n != 2 {
		t.Fatalf("after the gap: %d runs, want 2", n)
	}
}

func expire(t *testing.T, q *Queue, id string) {
	t.Helper()
	if _, err := q.db.Exec(context.Background(),
		`UPDATE task_queue SET lease_until = now() - interval '1 second' WHERE id = $1`, id); err != nil {
		t.Fatal(err)
	}
}

func status(t *testing.T, q *Queue, id string) string {
	t.Helper()
	var s string
	if err := q.db.QueryRow(context.Background(), `SELECT status FROM task_queue WHERE id = $1`, id).Scan(&s); err != nil {
		t.Fatal(err)
	}
	return s
}

func count(t *testing.T, q *Queue, user, kind string) int {
	t.Helper()
	var n int
	q.db.QueryRow(context.Background(), `SELECT COUNT(*) FROM task_queue WHERE user_id = $1 AND kind = $2`, user, kind).Scan(&n)
	return n
}

func waitUntil(t *testing.T, ok func() bool) {
	t.Helper()
	deadline := time.Now().Add(10 * time.Second)
	for time.Now().Before(deadline) {
		if ok() {
			return
		}
		time.Sleep(50 * time.Millisecond)
	}
	t.Fatal("condition not met within 10s")
}
