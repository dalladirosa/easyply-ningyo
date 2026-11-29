package feedback

import (
	"context"
	"net/http"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/dalladirosa/easyply-ningyo/server/internal/ai"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
)

type service struct {
	db     *pgxpool.Pool
	events *events.Log
	queue  *work.Queue
	models *ai.Models
}

// Register mounts the preference-note routes and the distil task. The scheduler queues the
// task for users with DistilAfter new signals (see app.periodic); the distil route queues
// it on demand.
func Register(rt *httpx.Router, runner *work.Runner, queue *work.Queue, log *events.Log, models *ai.Models) {
	s := &service{db: log.DB(), events: log, queue: queue, models: models}
	rt.Authed("GET /v1/feedback/notes", s.list)
	rt.Authed("PATCH /v1/feedback/notes/{id}", s.update)
	rt.Authed("DELETE /v1/feedback/notes/{id}", s.remove)
	rt.Authed("POST /v1/feedback/distil", s.requestDistil)
	runner.Handle("distil_feedback", s.distil)
}

func (s *service) newSignals(ctx context.Context, user string) (int, error) {
	var n int
	err := s.db.QueryRow(ctx, `SELECT count(*) FROM feedback_signals WHERE user_id=$1 AND distilled_at IS NULL`, user).Scan(&n)
	return n, err
}

func (s *service) list(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	ctx := r.Context()
	rows, err := s.db.Query(ctx, `SELECT id::text, text, state, created_at FROM feedback_notes
		WHERE user_id=$1 ORDER BY created_at DESC, id LIMIT 100`, u.ID)
	if err != nil {
		return err
	}
	notes, err := pgx.CollectRows(rows, func(row pgx.CollectableRow) (apigen.FeedbackNote, error) {
		var n apigen.FeedbackNote
		err := row.Scan(&n.ID, &n.Text, &n.State, &n.CreatedAt)
		n.CreatedAt = n.CreatedAt.UTC()
		return n, err
	})
	if err != nil {
		return err
	}
	fresh, err := s.newSignals(ctx, u.ID)
	if err != nil {
		return err
	}
	httpx.WriteJSON(w, http.StatusOK, apigen.FeedbackNotes{Notes: notes, NewSignals: fresh, DistilAfter: DistilAfter})
	return nil
}

func (s *service) update(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	var req apigen.UpdateFeedbackNoteRequest
	if err := httpx.DecodeJSON(r, &req); err != nil {
		return err
	}
	if req.Text == nil && req.State == nil {
		return apperr.Invalid("send text, state or both")
	}
	var text *string
	if req.Text != nil {
		one := clean(*req.Text, maxNote+1)
		if one == "" || runes(one) > maxNote {
			return apperr.Invalid("a note is one line of 1 to %d characters", maxNote)
		}
		text = &one
	}
	if req.State != nil && !req.State.Valid() {
		return apperr.Invalid("state must be pending, approved or rejected")
	}
	var n apigen.FeedbackNote
	err := s.db.QueryRow(r.Context(), `UPDATE feedback_notes SET text=COALESCE($3,text), state=COALESCE($4,state), updated_at=now()
		WHERE id=$1 AND user_id=$2 RETURNING id::text, text, state, created_at`, r.PathValue("id"), u.ID, text, req.State).
		Scan(&n.ID, &n.Text, &n.State, &n.CreatedAt)
	if err != nil {
		return err
	}
	n.CreatedAt = n.CreatedAt.UTC()
	httpx.WriteJSON(w, http.StatusOK, n)
	return nil
}

func (s *service) remove(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	tag, err := s.db.Exec(r.Context(), `DELETE FROM feedback_notes WHERE id=$1 AND user_id=$2`, r.PathValue("id"), u.ID)
	if err != nil {
		return err
	}
	if tag.RowsAffected() == 0 {
		return apperr.ErrNotFound
	}
	httpx.NoContent(w)
	return nil
}

func (s *service) requestDistil(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	ctx := r.Context()
	fresh, err := s.newSignals(ctx, u.ID)
	if err != nil {
		return err
	}
	if fresh == 0 {
		return apperr.Conflictf("no new skips, edits or replies to learn from")
	}
	if _, err := s.queue.Enqueue(ctx, s.db, u.ID, "distil_feedback", nil); err != nil {
		return err
	}
	w.WriteHeader(http.StatusAccepted)
	return nil
}
