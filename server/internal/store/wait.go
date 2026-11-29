package store

import (
	"context"
	"errors"
	"fmt"
	"log/slog"
	"strings"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgconn"
)

// Backoff is a bounded exponential delay: Initial, doubling up to Max.
type Backoff struct {
	Initial, Max time.Duration
}

// DefaultBackoff keeps a rebooting Mac's wait cheap (a probe every 30 s at most) while
// noticing Postgres within a second or two when it is merely restarting.
var DefaultBackoff = Backoff{Initial: time.Second, Max: 30 * time.Second}

func (b Backoff) delay(failures int) time.Duration {
	d := b.Initial
	for i := 1; i < failures && d < b.Max; i++ {
		d *= 2
	}
	return min(d, b.Max)
}

// WaitReady blocks until Postgres at url accepts a connection, probing with bounded
// backoff and logging each failure. It returns early with an error when waiting cannot
// help (malformed URL, wrong credentials, missing database) and with ctx's error when ctx
// ends first, so SIGTERM stays responsive.
func WaitReady(ctx context.Context, url string, log *slog.Logger, b Backoff) error {
	cfg, err := pgx.ParseConfig(url)
	if err != nil {
		return fmt.Errorf("DATABASE_URL: %w", err)
	}
	cfg.ConnectTimeout = 5 * time.Second
	log.Info("waiting for Postgres", "host", cfg.Host, "port", cfg.Port, "database", cfg.Database)
	start := time.Now()
	err = retry(ctx, b, permanent, func(ctx context.Context) error {
		conn, err := pgx.ConnectConfig(ctx, cfg)
		if err != nil {
			return err
		}
		defer conn.Close(context.WithoutCancel(ctx))
		return conn.Ping(ctx)
	}, func(attempt int, err error, next time.Duration) {
		log.Warn("Postgres is not answering yet; retrying",
			"attempt", attempt, "retry_in", next.String(), "waited", time.Since(start).Round(time.Second).String(),
			"error", err.Error())
	})
	if err != nil {
		return err
	}
	log.Info("Postgres answers", "waited", time.Since(start).Round(time.Millisecond).String())
	return nil
}

// retry runs attempt until it succeeds, fails permanently, or ctx ends. onFail sees every
// failed attempt that will be retried, with the delay before the next one.
func retry(ctx context.Context, b Backoff, fatal func(error) bool,
	attempt func(context.Context) error, onFail func(n int, err error, next time.Duration)) error {
	for n := 1; ; n++ {
		err := attempt(ctx)
		if err == nil {
			return nil
		}
		if ctx.Err() != nil {
			return ctx.Err()
		}
		if fatal(err) {
			return fmt.Errorf("connect to Postgres: %w", err)
		}
		next := b.delay(n)
		onFail(n, err, next)
		t := time.NewTimer(next)
		select {
		case <-ctx.Done():
			t.Stop()
			return ctx.Err()
		case <-t.C:
		}
	}
}

// permanent reports failures a longer wait will not fix. A rebooting Postgres or Docker
// shows up as refused/reset connections, timeouts, or "starting up" (57P03), all retried.
func permanent(err error) bool {
	var pgErr *pgconn.PgError
	if errors.As(err, &pgErr) {
		// 28xxx: bad credentials, 3D000: no such database.
		return strings.HasPrefix(pgErr.Code, "28") || pgErr.Code == "3D000"
	}
	return false
}
