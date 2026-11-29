// Package approvals prepares application packages, records approval decisions and
// leases applications to assisted submission sessions.
package approvals

import (
	"context"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/dalladirosa/easyply-ningyo/server/internal/ai"
	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
)

type service struct {
	db     *pgxpool.Pool
	events *events.Log
	queue  *work.Queue
	models *ai.Models
}

// Register mounts the authenticated application, approval and session routes and
// registers the prepare worker. Each prepare task owns one immutable package version ID.
func Register(rt *httpx.Router, runner *work.Runner, queue *work.Queue, log *events.Log, models *ai.Models) {
	s := &service{db: log.DB(), events: log, queue: queue, models: models}
	rt.Authed("GET /v1/applications/{id}", s.detail)
	rt.Authed("PATCH /v1/applications/{id}", s.move)
	rt.Authed("POST /v1/applications/{id}/prepare", s.enqueuePrepare)
	rt.Authed("GET /v1/applications/{id}/cv.pdf", s.cvPDF)
	rt.Authed("GET /v1/approvals", s.list)
	rt.Authed("POST /v1/approvals/{id}/resolve", s.resolve)
	rt.Authed("POST /v1/applications/{id}/apply-session", s.openSession)
	rt.Authed("POST /v1/apply-sessions/{id}/evidence", s.evidence)
	rt.Authed("POST /v1/apply-sessions/{id}/abandon", s.abandon)
	runner.Handle("prepare:", s.prepare)
}

// change commits mutations with their events before waking the user's live feed.
func (s *service) change(ctx context.Context, user string, f func(pgx.Tx) error) error {
	if err := store.InTx(ctx, s.db, f); err != nil {
		return err
	}
	s.events.Bus().Notify(user)
	return nil
}

func applicationUpdated(ctx context.Context, q store.Querier, user, app string, payload any) error {
	_, err := events.Append(ctx, q, user, "application.updated", "application", app, payload)
	return err
}
