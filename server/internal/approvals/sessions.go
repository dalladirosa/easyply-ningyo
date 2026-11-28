package approvals

import (
	"context"
	"net/http"

	"github.com/jackc/pgx/v5"

	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/jobs"
	"github.com/dalladirosa/easyply-ningyo/server/internal/notify"
)

func (s *service) openSession(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	result, err := s.takeLease(r.Context(), u.ID, r.PathValue("id"))
	if err != nil {
		return err
	}
	httpx.WriteJSON(w, http.StatusOK, result)
	return nil
}

// takeLease serializes session creation on the application row, including when a user
// manually moved the card back to an eligible state without closing its first session.
func (s *service) takeLease(ctx context.Context, user, app string) (apigen.OpenApplySession, error) {
	var result apigen.OpenApplySession
	err := s.change(ctx, user, func(tx pgx.Tx) error {
		var status jobs.Status
		if err := tx.QueryRow(ctx, `SELECT a.status,j.url FROM applications a JOIN jobs j ON j.id=a.job_id
			WHERE a.id=$1 AND a.user_id=$2 FOR UPDATE OF a`, app, user).Scan(&status, &result.URL); err != nil {
			return err
		}
		if status != jobs.ReadyToSubmit && status != jobs.Prepared {
			return apperr.Conflictf("application is %s, not ready_to_submit", status)
		}
		var open bool
		if err := tx.QueryRow(ctx, `SELECT EXISTS(SELECT FROM apply_sessions WHERE application_id=$1 AND state='open')`, app).Scan(&open); err != nil {
			return err
		}
		if open {
			return apperr.Conflictf("an apply session is already open")
		}
		if err := tx.QueryRow(ctx, `INSERT INTO apply_sessions(user_id,application_id,url) VALUES($1,$2,$3) RETURNING id::text`,
			user, app, result.URL).Scan(&result.SessionID); err != nil {
			return err
		}
		return moveApplication(ctx, tx, user, app, jobs.Submitting)
	})
	return result, err
}

func (s *service) abandon(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	return s.closeSession(w, r, u, nil)
}

func (s *service) evidence(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	var req apigen.SubmissionEvidence
	if err := httpx.DecodeJSON(r, &req); err != nil {
		return err
	}
	return s.closeSession(w, r, u, &req)
}

// closeSession consumes a lease once. A user report or unconfirmed click does not
// overwrite a prior submitted_at; only confirmation emits a submission notification.
func (s *service) closeSession(w http.ResponseWriter, r *http.Request, u httpx.User, evidence *apigen.SubmissionEvidence) error {
	ctx, id := r.Context(), r.PathValue("id")
	err := s.change(ctx, u.ID, func(tx pgx.Tx) error {
		var app, state string
		if err := tx.QueryRow(ctx, `SELECT application_id::text,state FROM apply_sessions WHERE id=$1 AND user_id=$2 FOR UPDATE`, id, u.ID).
			Scan(&app, &state); err != nil {
			return err
		}
		if state != "open" {
			return apperr.Conflictf("session is closed")
		}
		if evidence == nil {
			if _, err := tx.Exec(ctx, `UPDATE apply_sessions SET state='abandoned',closed_at=now() WHERE id=$1`, id); err != nil {
				return err
			}
			return moveApplication(ctx, tx, u.ID, app, jobs.ReadyToSubmit)
		}
		status := jobs.Unconfirmed
		switch evidence.Kind {
		case "confirmation_page":
			status = jobs.Submitted
		case "submit_clicked_no_confirmation", "user_reported":
		default:
			return apperr.Invalid("unknown evidence kind")
		}
		if _, err := tx.Exec(ctx, `UPDATE apply_sessions SET state='evidence',closed_at=now() WHERE id=$1`, id); err != nil {
			return err
		}
		_, err := tx.Exec(ctx, `UPDATE applications SET status=$2, submitted_at=CASE WHEN $2='submitted' THEN now() ELSE submitted_at END,
			evidence=$3, updated_at=now() WHERE id=$1`, app, status,
			map[string]any{"kind": evidence.Kind, "url": evidence.URL, "matched_text": evidence.MatchedText, "session": id})
		if err != nil {
			return err
		}
		if err := applicationUpdated(ctx, tx, u.ID, app, map[string]any{"status": status, "evidence": evidence.Kind}); err != nil {
			return err
		}
		if status == jobs.Submitted {
			_, err = notify.Append(ctx, tx, u.ID, notify.Notification{Kind: "job_opportunity", Title: "Application submitted",
				Body: "Evidence confirmed the submission.", Priority: 1, EntityKind: "application", EntityID: app})
		}
		return err
	})
	if err != nil {
		return err
	}
	httpx.NoContent(w)
	return nil
}
