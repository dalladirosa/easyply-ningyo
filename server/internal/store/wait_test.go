package store

import (
	"context"
	"errors"
	"testing"
	"time"

	"github.com/jackc/pgx/v5/pgconn"
)

func TestBackoffDoublesToItsCap(t *testing.T) {
	b := Backoff{Initial: time.Second, Max: 10 * time.Second}
	want := []time.Duration{1, 2, 4, 8, 10, 10, 10}
	for i, w := range want {
		if got := b.delay(i + 1); got != w*time.Second {
			t.Errorf("delay after failure %d = %v, want %v", i+1, got, w*time.Second)
		}
	}
}

var fast = Backoff{Initial: time.Millisecond, Max: 4 * time.Millisecond}

func noFail(int, error, time.Duration) {}

func TestRetrySucceedsEventually(t *testing.T) {
	calls := 0
	var delays []time.Duration
	err := retry(context.Background(), fast, permanent, func(context.Context) error {
		calls++
		if calls < 5 {
			return errors.New("connection refused")
		}
		return nil
	}, func(n int, _ error, next time.Duration) {
		if n != len(delays)+1 {
			t.Errorf("onFail attempt = %d, want %d", n, len(delays)+1)
		}
		delays = append(delays, next)
	})
	if err != nil || calls != 5 {
		t.Fatalf("err = %v after %d calls, want success on call 5", err, calls)
	}
	want := []time.Duration{1, 2, 4, 4}
	for i, w := range want {
		if delays[i] != w*time.Millisecond {
			t.Fatalf("delays = %v, want 1ms, 2ms, 4ms, 4ms", delays)
		}
	}
}

func TestRetryStopsWhenContextIsCancelledWhileWaiting(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	slow := Backoff{Initial: time.Hour, Max: time.Hour}
	done := make(chan error, 1)
	go func() {
		done <- retry(ctx, slow, permanent, func(context.Context) error { return errors.New("refused") },
			func(int, error, time.Duration) { cancel() }) // cancel while the hour-long sleep starts
	}()
	select {
	case err := <-done:
		if !errors.Is(err, context.Canceled) {
			t.Fatalf("err = %v, want context.Canceled", err)
		}
	case <-time.After(5 * time.Second):
		t.Fatal("retry kept sleeping after its context was cancelled")
	}
}

func TestRetryStopsWhenContextIsCancelledDuringAttempt(t *testing.T) {
	ctx, cancel := context.WithCancel(context.Background())
	calls := 0
	err := retry(ctx, fast, permanent, func(ctx context.Context) error {
		calls++
		cancel()
		return ctx.Err()
	}, noFail)
	if !errors.Is(err, context.Canceled) || calls != 1 {
		t.Fatalf("err = %v after %d calls, want context.Canceled after 1", err, calls)
	}
}

func TestRetryGivesUpOnPermanentErrors(t *testing.T) {
	for name, code := range map[string]string{"bad password": "28P01", "missing database": "3D000"} {
		t.Run(name, func(t *testing.T) {
			calls := 0
			err := retry(context.Background(), fast, permanent, func(context.Context) error {
				calls++
				return &pgconn.PgError{Code: code}
			}, noFail)
			if err == nil || calls != 1 {
				t.Fatalf("err = %v after %d calls, want failure on the first", err, calls)
			}
		})
	}
}

func TestStartingUpIsNotPermanent(t *testing.T) {
	// 57P03: "the database system is starting up", seen while the container initialises.
	if permanent(&pgconn.PgError{Code: "57P03"}) || permanent(errors.New("dial tcp: connection refused")) {
		t.Fatal("a Postgres that is still starting must be retried")
	}
}

func TestWaitReadyRejectsMalformedURL(t *testing.T) {
	if err := WaitReady(context.Background(), "postgres://%zz", nil, fast); err == nil {
		t.Fatal("malformed DATABASE_URL must fail at once")
	}
}
