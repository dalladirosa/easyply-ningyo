// Package app wires the server together: one place builds every dependency, mounts every
// route and worker handler, and runs the HTTP server, workers and scheduler until shutdown.
package app

import (
	"context"
	"errors"
	"log/slog"
	"net"
	"net/http"
	"time"

	"github.com/jackc/pgx/v5/pgxpool"
	"golang.org/x/sync/errgroup"

	"github.com/dalladirosa/easyply-ningyo/server/internal/ai"
	"github.com/dalladirosa/easyply-ningyo/server/internal/auth"
	"github.com/dalladirosa/easyply-ningyo/server/internal/config"
	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/feedback"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/secret"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
)

// Version is reported by /internal/metrics; set with -ldflags at build time.
var Version = "dev"

type App struct {
	cfg       config.Config
	log       *slog.Logger
	db        *pgxpool.Pool
	router    *httpx.Router
	runner    *work.Runner
	scheduler *work.Scheduler
}

// Deps is what each feature's wire function receives to build itself, mount its routes
// on Router and register its task handlers on Runner.
type Deps struct {
	Config config.Config
	Log    *slog.Logger
	DB     *pgxpool.Pool
	Box    *secret.Box
	Events *events.Log
	Queue  *work.Queue
	Runner *work.Runner
	Router *httpx.Router
	Models *ai.Models
}

// New connects, migrates and wires everything. Close releases the pool.
func New(ctx context.Context, cfg config.Config, log *slog.Logger) (*App, error) {
	db, err := store.Open(ctx, cfg.DatabaseURL)
	if err != nil {
		return nil, err
	}
	if err := store.Migrate(ctx, db); err != nil {
		db.Close()
		return nil, err
	}
	box, err := secret.NewBox(cfg.EncryptionKey)
	if err != nil {
		db.Close()
		return nil, err
	}
	accounts := auth.New(db, cfg.TokenTTL)
	models := ai.NewModels(db, box, cfg.AIProvider, cfg.AIModel, cfg.AIAPIKey, cfg.AllowLocalProviders)
	eventLog := events.NewLog(db, events.NewBus())
	queue := work.NewQueue(db)
	runner := work.NewRunner(queue, log, cfg.Workers)
	router := httpx.NewRouter(accounts, log)

	router.Public("GET /health", func(w http.ResponseWriter, r *http.Request) error {
		// Healthy means the database answers, not just that the process runs.
		ctx, cancel := context.WithTimeout(r.Context(), 2*time.Second)
		defer cancel()
		if err := db.Ping(ctx); err != nil {
			log.Warn("health check: Postgres is not answering", "error", err)
			httpx.WriteJSON(w, http.StatusServiceUnavailable, map[string]bool{"ok": false})
			return nil
		}
		httpx.WriteJSON(w, http.StatusOK, map[string]bool{"ok": true})
		return nil
	})
	router.Public("GET /internal/metrics", metrics(db))
	accounts.Register(router)
	eventLog.Register(router)
	models.Register(router)

	d := &Deps{Config: cfg, Log: log, DB: db, Box: box, Events: eventLog, Queue: queue,
		Runner: runner, Router: router, Models: models}
	for _, wire := range []func(*Deps) error{wireProfile, wirePipeline, wireApprovals, wireMail, wireFeedback} {
		if err := wire(d); err != nil {
			db.Close()
			return nil, err
		}
	}
	return &App{
		cfg:       cfg,
		log:       log,
		db:        db,
		router:    router,
		runner:    runner,
		scheduler: work.NewScheduler(db, queue, runner, log, periodic),
	}, nil
}

// periodic lists the recurring jobs. A job only runs once its handler is registered.
var periodic = []work.Periodic{
	{Kind: "deadline_reminders", Every: 15 * time.Minute},
	{Kind: "refresh_fx", Every: 24 * time.Hour},
	{Kind: "retention_sweep", Every: 24 * time.Hour},
	{Kind: "daily_report", Every: 24 * time.Hour},
	{Kind: "sync_gmail", Every: 5 * time.Minute,
		Users: `SELECT DISTINCT user_id::text AS id FROM email_connections WHERE enabled`},
	{Kind: "distil_feedback", Every: time.Hour, Users: feedback.EligibleUsers()},
}

func (a *App) Close() { a.db.Close() }

// Run serves until ctx is cancelled (SIGINT/SIGTERM), then stops taking requests and
// work, lets in-flight requests finish within a bound, and waits for the workers.
func (a *App) Run(ctx context.Context) error {
	ln, err := net.Listen("tcp", a.cfg.BindAddr)
	if err != nil {
		return err
	}
	srv := &http.Server{
		Handler:           a.router,
		ReadHeaderTimeout: 10 * time.Second,
		ReadTimeout:       2 * time.Minute, // uploads; SSE needs no request body
		IdleTimeout:       2 * time.Minute,
		// No WriteTimeout: the event feed is long-lived and sets per-write deadlines.
	}
	a.log.Info("career-server listening", "addr", ln.Addr().String())

	g, ctx := errgroup.WithContext(ctx)
	g.Go(func() error {
		if err := srv.Serve(ln); !errors.Is(err, http.ErrServerClosed) {
			return err
		}
		return nil
	})
	g.Go(func() error {
		<-ctx.Done()
		shutdown, cancel := context.WithTimeout(context.WithoutCancel(ctx), 10*time.Second)
		defer cancel()
		return srv.Shutdown(shutdown)
	})
	g.Go(func() error { return a.runner.Run(ctx) })
	g.Go(func() error { return a.scheduler.Run(ctx) })
	return g.Wait()
}

// metrics serves GET /internal/metrics: queue depth and counts, nothing sensitive.
func metrics(db *pgxpool.Pool) httpx.HandlerFunc {
	return func(w http.ResponseWriter, r *http.Request) error {
		var pending, running, dead, users, events24h int64
		err := db.QueryRow(r.Context(), `
			SELECT
			  (SELECT COUNT(*) FROM task_queue WHERE status = 'pending'),
			  (SELECT COUNT(*) FROM task_queue WHERE status = 'running'),
			  (SELECT COUNT(*) FROM task_queue WHERE status = 'dead'),
			  (SELECT COUNT(*) FROM users),
			  (SELECT COUNT(*) FROM events WHERE created_at > now() - interval '24 hours')`).
			Scan(&pending, &running, &dead, &users, &events24h)
		if err != nil {
			return err
		}
		httpx.WriteJSON(w, http.StatusOK, map[string]any{
			"queue":      map[string]int64{"pending": pending, "running": running, "dead": dead},
			"users":      users,
			"events_24h": events24h,
			"version":    Version,
		})
		return nil
	}
}
