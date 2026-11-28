package work

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"strings"
	"sync"
	"time"
)

const (
	idlePoll   = 5 * time.Second
	renewEvery = lease / 3
	// taskDeadline bounds one run; handlers must also bound their own outbound calls.
	taskDeadline = 10 * time.Minute
)

// Handler runs one task. Returning an error schedules a retry.
type Handler func(ctx context.Context, t *Task) error

// Runner executes queued tasks on a fixed number of workers.
type Runner struct {
	q        *Queue
	log      *slog.Logger
	workers  int
	mu       sync.RWMutex
	handlers map[string]Handler
}

func NewRunner(q *Queue, log *slog.Logger, workers int) *Runner {
	return &Runner{q: q, log: log, workers: workers, handlers: map[string]Handler{}}
}

// Handle registers h for kind. A kind ending in ':' ("evaluate:") matches every subject.
func (r *Runner) Handle(kind string, h Handler) {
	r.mu.Lock()
	defer r.mu.Unlock()
	if _, dup := r.handlers[kind]; dup {
		panic("work: duplicate handler for " + kind)
	}
	r.handlers[kind] = h
}

// Handles reports whether some handler accepts kind.
func (r *Runner) Handles(kind string) bool {
	return r.handler(kind) != nil
}

func (r *Runner) handler(kind string) Handler {
	r.mu.RLock()
	defer r.mu.RUnlock()
	if h, ok := r.handlers[kind]; ok {
		return h
	}
	if i := strings.IndexByte(kind, ':'); i >= 0 {
		return r.handlers[kind[:i+1]]
	}
	return nil
}

// Run blocks until ctx is cancelled, then waits for in-flight tasks to stop.
func (r *Runner) Run(ctx context.Context) error {
	var wg sync.WaitGroup
	for range r.workers {
		wg.Go(func() { r.loop(ctx) })
	}
	wg.Go(func() { r.pruneDaily(ctx) })
	wg.Wait()
	return nil
}

func (r *Runner) loop(ctx context.Context) {
	for ctx.Err() == nil {
		t, err := r.q.claim(ctx)
		if err != nil {
			if ctx.Err() == nil {
				r.log.Warn("queue claim", "error", err)
			}
			r.sleep(ctx)
			continue
		}
		if t == nil {
			r.sleep(ctx)
			continue
		}
		r.run(ctx, t)
	}
}

// sleep waits for a wake, the idle poll, or shutdown.
func (r *Runner) sleep(ctx context.Context) {
	timer := time.NewTimer(idlePoll)
	defer timer.Stop()
	select {
	case <-ctx.Done():
	case <-r.q.wake:
	case <-timer.C:
	}
}

func (r *Runner) run(ctx context.Context, t *Task) {
	log := r.log.With("task", t.ID, "kind", kindClass(t.Kind), "attempt", t.Attempts)
	taskCtx, cancel := context.WithTimeout(ctx, taskDeadline)
	defer cancel()

	// Keep the lease while the handler works; a lost lease cancels the run.
	renewDone := make(chan struct{})
	go func() {
		defer close(renewDone)
		tick := time.NewTicker(renewEvery)
		defer tick.Stop()
		for {
			select {
			case <-taskCtx.Done():
				return
			case <-tick.C:
				if err := r.q.renew(taskCtx, t); err != nil {
					if taskCtx.Err() == nil {
						log.Warn("lease renewal failed; stopping task", "error", err)
						cancel()
					}
					return
				}
			}
		}
	}()

	err := r.call(taskCtx, t)
	cancel()
	<-renewDone

	// Database bookkeeping must happen even when shutdown cancelled ctx.
	bg, stop := context.WithTimeout(context.WithoutCancel(ctx), 10*time.Second)
	defer stop()
	switch {
	case err == nil:
		if ferr := r.q.finish(bg, t); ferr != nil {
			log.Warn("task finish", "error", ferr)
		}
	case ctx.Err() != nil:
		// Shutting down: hand the task back without counting the attempt.
		if rerr := r.q.release(bg, t); rerr != nil && !errors.Is(rerr, ErrLeaseLost) {
			log.Warn("task release", "error", rerr)
		}
	default:
		log.Warn("task failed", "error", err)
		if ferr := r.q.fail(bg, t, err); ferr != nil && !errors.Is(ferr, ErrLeaseLost) {
			log.Warn("task fail record", "error", ferr)
		}
	}
}

// call runs the handler, turning a panic into a failed attempt.
func (r *Runner) call(ctx context.Context, t *Task) (err error) {
	h := r.handler(t.Kind)
	if h == nil {
		return fmt.Errorf("no handler for task kind %q", kindClass(t.Kind))
	}
	defer func() {
		if p := recover(); p != nil {
			err = fmt.Errorf("handler panic: %v", p)
		}
	}()
	return h(ctx, t)
}

func (r *Runner) pruneDaily(ctx context.Context) {
	tick := time.NewTicker(time.Hour)
	defer tick.Stop()
	for {
		select {
		case <-ctx.Done():
			return
		case <-tick.C:
			if err := r.q.prune(ctx); err != nil && ctx.Err() == nil {
				r.log.Warn("queue prune", "error", err)
			}
		}
	}
}

// kindClass drops the subject for logs: "evaluate:<id>" -> "evaluate:".
func kindClass(kind string) string {
	if i := strings.IndexByte(kind, ':'); i >= 0 {
		return kind[:i+1]
	}
	return kind
}
