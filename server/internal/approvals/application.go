package approvals

import (
	"context"
	"net/http"
	"slices"
	"strings"
	"unicode/utf8"

	"github.com/jackc/pgx/v5"

	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"github.com/dalladirosa/easyply-ningyo/server/internal/feedback"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/jobs"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
	"github.com/dalladirosa/easyply-ningyo/server/internal/tailor"
)

func (s *service) detail(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	ctx, id := r.Context(), r.PathValue("id")
	var d apigen.ApplicationDetail
	var cv []byte
	err := s.db.QueryRow(ctx, `SELECT a.id::text, j.title, j.company, j.location, j.url, a.status,
		a.score, a.package, a.updated_at::text, a.score_reasons, a.compensation, a.notes, a.submitted_at::text,
		p.cv, p.cv_error
		FROM applications a JOIN jobs j ON j.id = a.job_id
		LEFT JOIN LATERAL (SELECT cv, cv_error FROM packages WHERE application_id = a.id ORDER BY version DESC LIMIT 1) p ON true
		WHERE a.id = $1 AND a.user_id = $2`, id, u.ID).
		Scan(&d.ID, &d.Title, &d.Company, &d.Location, &d.URL, &d.Status, &d.Score,
			&d.Package, &d.UpdatedAt, &d.Reasons, &d.Compensation, &d.Notes, &d.SubmittedAt, &cv, &d.CvError)
	if err != nil {
		return err
	}
	if saved, err := decodeCV(cv); err != nil {
		return err
	} else if saved != nil {
		facts, err := tailor.LoadFacts(ctx, s.db, u.ID)
		if err != nil {
			return err
		}
		d.Cv = cvView(saved, facts, d.Company)
	}
	rows, err := s.db.Query(ctx, `SELECT id::text, kind, question, category, proposed, state
		FROM approvals WHERE application_id = $1 ORDER BY created_at LIMIT 50`, id)
	if err != nil {
		return err
	}
	d.Approvals, err = pgx.CollectRows(rows, func(row pgx.CollectableRow) (apigen.ApplicationApproval, error) {
		var a apigen.ApplicationApproval
		err := row.Scan(&a.ID, &a.Kind, &a.Question, &a.Category, &a.Proposed, &a.State)
		return a, err
	})
	if err != nil {
		return err
	}
	rows, err = s.db.Query(ctx, `SELECT e.id::text, e.sender, e.subject, e.received_at
		FROM emails e JOIN email_connections c ON c.id = e.connection_id
		WHERE c.user_id = $1 AND (e.sender ILIKE '%' || $2 || '%' OR e.subject ILIKE '%' || $2 || '%')
		ORDER BY e.received_at DESC LIMIT 10`, u.ID, d.Company)
	if err != nil {
		return err
	}
	d.Emails, err = pgx.CollectRows(rows, func(row pgx.CollectableRow) (apigen.ApplicationEmail, error) {
		var e apigen.ApplicationEmail
		err := row.Scan(&e.ID, &e.Sender, &e.Subject, &e.ReceivedAt)
		if e.ReceivedAt != nil {
			*e.ReceivedAt = e.ReceivedAt.UTC()
		}
		return e, err
	})
	if err != nil {
		return err
	}
	httpx.WriteJSON(w, http.StatusOK, d)
	return nil
}

var manualStages = []string{"discovered", "submitted", "assessment", "interview", "offer", "rejected", "withdrawn", "skipped", "needs_review"}

func (s *service) move(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	var req apigen.SetStatusRequest
	if err := httpx.DecodeJSON(r, &req); err != nil {
		return err
	}
	if !slices.Contains(manualStages, string(req.Status)) {
		return apperr.Invalid("status must be one of %s", strings.Join(manualStages, ", "))
	}
	var reason string
	if req.Reason != nil {
		if req.Status != apigen.ApplicationStatus(jobs.Skipped) {
			return apperr.Invalid("a reason goes only with status skipped")
		}
		if reason = strings.TrimSpace(*req.Reason); utf8.RuneCountInString(reason) > feedback.MaxReason {
			return apperr.Invalid("reason is limited to %d characters", feedback.MaxReason)
		}
	}
	ctx := r.Context()
	err := s.change(ctx, u.ID, func(tx pgx.Tx) error {
		return userMove(ctx, tx, u.ID, r.PathValue("id"), jobs.Status(req.Status), reason)
	})
	if err != nil {
		return err
	}
	httpx.NoContent(w)
	return nil
}

// userMove is a move the user chose, so it is also feedback: a skip (with the reason given) or
// an employer's reply the user reports by hand. Moving a card to the stage it is in teaches nothing.
func userMove(ctx context.Context, tx pgx.Tx, user, app string, status jobs.Status, reason string) error {
	var prev jobs.Status
	if err := tx.QueryRow(ctx, `SELECT status FROM applications WHERE id=$1 AND user_id=$2 FOR UPDATE`, app, user).Scan(&prev); err != nil {
		return err
	}
	if err := moveApplication(ctx, tx, user, app, status); err != nil || prev == status {
		return err
	}
	switch status {
	case jobs.Skipped:
		return feedback.RecordSkip(ctx, tx, user, app, reason)
	case jobs.Rejected, jobs.Interview, jobs.Offer:
		return feedback.RecordOutcome(ctx, tx, user, app, string(status))
	}
	return nil
}

func moveApplication(ctx context.Context, q store.Querier, user, app string, status jobs.Status) error {
	ok, err := jobs.SetStatus(ctx, q, user, app, status)
	if err != nil {
		return err
	}
	if !ok {
		return apperr.ErrNotFound
	}
	return applicationUpdated(ctx, q, user, app, map[string]jobs.Status{"status": status})
}

func (s *service) enqueuePrepare(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	ctx := r.Context()
	var id string
	if err := s.db.QueryRow(ctx, `SELECT id::text FROM applications WHERE id = $1 AND user_id = $2`, r.PathValue("id"), u.ID).Scan(&id); err != nil {
		return err
	}
	if _, err := s.queue.Enqueue(ctx, s.db, u.ID, "prepare:"+id, nil); err != nil {
		return err
	}
	w.WriteHeader(http.StatusAccepted)
	return nil
}
