// Package profile manages career facts, source documents, import review and search preferences.
package profile

import (
	"github.com/dalladirosa/easyply-ningyo/server/internal/ai"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/secret"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
	"github.com/jackc/pgx/v5/pgxpool"
)

type service struct {
	db     *pgxpool.Pool
	box    *secret.Box
	queue  *work.Queue
	models *ai.Models
}

// Register mounts the authenticated profile routes and the durable extractor.
func Register(rt *httpx.Router, runner *work.Runner, db *pgxpool.Pool, box *secret.Box, queue *work.Queue, models *ai.Models) {
	s := &service{db: db, box: box, queue: queue, models: models}
	rt.Authed("GET /v1/profile/facts", s.listFacts)
	rt.Authed("POST /v1/profile/facts", s.createFact)
	rt.Authed("PATCH /v1/profile/facts/{id}", s.updateFact)
	rt.Authed("DELETE /v1/profile/facts/{id}", s.deleteFact)
	rt.Authed("POST /v1/profile/tombstones", s.createTombstone)
	rt.Authed("GET /v1/documents", s.listDocs)
	rt.AuthedLimit("POST /v1/documents", maxDocument+(64<<10), s.uploadDoc)
	rt.Authed("GET /v1/documents/{id}", s.downloadDoc)
	rt.Authed("DELETE /v1/documents/{id}", s.deleteDoc)
	rt.Authed("POST /v1/imports", s.startImport)
	rt.Authed("GET /v1/imports/{id}", s.getImport)
	rt.Authed("PATCH /v1/imports/{id}/candidates/{cid}", s.decideCandidate)
	rt.Authed("POST /v1/imports/{id}/apply", s.applyImport)
	rt.Authed("GET /v1/preferences", s.getPreferences)
	rt.Authed("PUT /v1/preferences", s.putPreferences)
	runner.Handle("extract:", s.extract)
}
