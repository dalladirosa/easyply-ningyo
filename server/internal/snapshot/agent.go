package snapshot

import (
	"context"
	"net/http"
	"strings"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
)

type service struct {
	db    *pgxpool.Pool
	log   *events.Log
	queue *work.Queue
}

// Register mounts the island snapshot and the agent controls that share its state.
func Register(rt *httpx.Router, db *pgxpool.Pool, log *events.Log, queue *work.Queue) {
	s := service{db, log, queue}
	rt.Authed("GET /v1/snapshot", s.get)
	rt.Authed("GET /v1/agent/state", s.state)
	rt.Authed("PATCH /v1/agent/paused", s.pause)
	rt.Authed("POST /v1/agent/discovery", s.discover)
}

func agentSummary(ctx context.Context, q store.Querier, user string) (apigen.AgentSummary, error) {
	var a apigen.AgentSummary
	err := q.QueryRow(ctx, `SELECT COALESCE(p.policy->'paused'='true'::jsonb,false),COALESCE(CASE WHEN jsonb_typeof(p.policy->'autonomy')='string' THEN p.policy->>'autonomy' END,'copilot'),
	(SELECT kind FROM task_queue WHERE user_id=$1 AND status='running' ORDER BY created_at LIMIT 1)
	FROM (VALUES (1)) AS base(n) LEFT JOIN preferences p ON p.user_id=$1`, user).Scan(&a.Paused, &a.Autonomy, &a.Current)
	if err != nil {
		return a, err
	}
	a.Paused = a.Paused || a.Autonomy == "off"
	switch {
	case a.Paused:
		a.State = apigen.AgentStatePaused
		a.Current = nil
	case a.Current == nil:
		a.State = apigen.AgentStateIdle
	case strings.HasPrefix(*a.Current, "discovery"), strings.HasPrefix(*a.Current, "fetch_job"):
		a.State = apigen.AgentStateSearching
	case strings.HasPrefix(*a.Current, "evaluate"):
		a.State = apigen.AgentStateEvaluating
	case strings.HasPrefix(*a.Current, "prepare"):
		a.State = apigen.AgentStatePreparing
	case strings.HasPrefix(*a.Current, "submit"):
		a.State = apigen.AgentStateSubmitting
	default:
		a.State = apigen.AgentStateMonitoring
	}
	return a, nil
}
func (s service) state(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	a, err := agentSummary(r.Context(), s.db, u.ID)
	if err == nil {
		httpx.WriteJSON(w, 200, apigen.AgentStateResponse{Agent: a})
	}
	return err
}
func (s service) pause(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	var body struct {
		Paused *bool `json:"paused"`
	}
	if err := httpx.DecodeJSON(r, &body); err != nil {
		return err
	}
	if body.Paused == nil {
		return apperr.Invalid("paused is required")
	}
	ctx := r.Context()
	err := store.InTx(ctx, s.db, func(tx pgx.Tx) error {
		_, err := tx.Exec(ctx, `INSERT INTO preferences (user_id,policy) VALUES ($1,jsonb_build_object('paused',$2::boolean)) ON CONFLICT (user_id) DO UPDATE SET policy=jsonb_set(CASE WHEN jsonb_typeof(preferences.policy)='object' THEN preferences.policy ELSE '{}' END,'{paused}',to_jsonb($2::boolean)),updated_at=now()`, u.ID, *body.Paused)
		if err != nil {
			return err
		}
		_, err = events.Append(ctx, tx, u.ID, "agent.paused", "agent", "", body)
		return err
	})
	if err != nil {
		return err
	}
	s.log.Bus().Notify(u.ID)
	httpx.WriteJSON(w, 200, body)
	return nil
}
func (s service) discover(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	ctx := r.Context()
	a, err := agentSummary(ctx, s.db, u.ID)
	if err != nil {
		return err
	}
	if a.Paused {
		return apperr.Conflictf("the agent is paused; resume it first")
	}
	id, err := s.queue.Enqueue(ctx, s.db, u.ID, "discovery", nil)
	if err != nil {
		return err
	}
	var reply apigen.DiscoveryQueued
	reply.Task.ID = id
	reply.Task.Kind = "discovery"
	httpx.WriteJSON(w, 202, reply)
	return nil
}
