package approvals

import (
	"context"
	"net/http"
	"strings"

	"github.com/jackc/pgx/v5"

	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/feedback"
	"github.com/dalladirosa/easyply-ningyo/server/internal/httpx"
	"github.com/dalladirosa/easyply-ningyo/server/internal/jobs"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
)

func (s *service) list(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	rows, err := s.db.Query(r.Context(), `SELECT id::text, application_id::text, kind, question, category, proposed,
		answer_source, risk, expires_at FROM approvals WHERE user_id = $1 AND state = 'pending' ORDER BY created_at LIMIT 50`, u.ID)
	if err != nil {
		return err
	}
	items, err := pgx.CollectRows(rows, func(row pgx.CollectableRow) (apigen.PendingApproval, error) {
		var a apigen.PendingApproval
		err := row.Scan(&a.ID, &a.ApplicationID, &a.Kind, &a.Question, &a.Category, &a.ProposedAnswer, &a.AnswerSource, &a.Risk, &a.ExpiresAt)
		if a.ExpiresAt != nil {
			*a.ExpiresAt = a.ExpiresAt.UTC()
		}
		return a, err
	})
	if err != nil {
		return err
	}
	httpx.WriteJSON(w, http.StatusOK, apigen.PendingApprovals{Approvals: items})
	return nil
}

func (s *service) resolve(w http.ResponseWriter, r *http.Request, u httpx.User) error {
	var req apigen.ResolveApprovalRequest
	if err := httpx.DecodeJSON(r, &req); err != nil {
		return err
	}
	ctx := r.Context()
	if err := s.change(ctx, u.ID, func(tx pgx.Tx) error {
		return resolveApproval(ctx, tx, u.ID, r.PathValue("id"), req)
	}); err != nil {
		return err
	}
	httpx.NoContent(w)
	return nil
}

func resolveApproval(ctx context.Context, tx pgx.Tx, user, id string, req apigen.ResolveApprovalRequest) error {
	// Lock the application before its approval, as prepare does. Concurrent decisions
	// on different asks then agree about whether anything is still pending.
	_, err := tx.Exec(ctx, `SELECT a.id FROM applications a JOIN approvals p ON p.application_id=a.id
		WHERE p.id=$1 AND p.user_id=$2 FOR UPDATE OF a`, id, user)
	if err != nil {
		return err
	}
	var app *string
	var kind, field, category, question string
	var proposed *string
	if err := tx.QueryRow(ctx, `SELECT application_id::text, kind, field, category, question, proposed FROM approvals
		WHERE id=$1 AND user_id=$2 AND state='pending' FOR UPDATE`, id, user).Scan(&app, &kind, &field, &category, &question, &proposed); err != nil {
		return err
	}
	var state string
	switch req.Decision {
	case "approve":
		state = "approved"
	case "skip", "skip_application":
		state = "skipped"
	default:
		return apperr.Invalid("decision must be approve|skip|skip_application")
	}
	if _, err := tx.Exec(ctx, `UPDATE approvals SET state=$2, answer=$3, resolved_at=now() WHERE id=$1`, id, state, req.Answer); err != nil {
		return err
	}
	if state == "approved" && kind == "screening_answer" && proposed != nil && req.Answer != nil && learnsFromEdit(category) &&
		strings.TrimSpace(*proposed) != "" && strings.TrimSpace(*req.Answer) != "" && strings.TrimSpace(*proposed) != strings.TrimSpace(*req.Answer) {
		if err := feedback.RecordAnswerEdit(ctx, tx, user, question, category, *proposed, *req.Answer); err != nil {
			return err
		}
	}
	if req.SaveForReuse != nil && *req.SaveForReuse && req.Answer != nil {
		if _, err := tx.Exec(ctx, `INSERT INTO saved_answers(user_id, category, answer) VALUES ($1,$2,$3)
			ON CONFLICT (user_id,category) DO UPDATE SET answer=EXCLUDED.answer`, user, category, req.Answer); err != nil {
			return err
		}
	}
	if app != nil {
		switch {
		case req.Decision == "skip_application":
			err = userMove(ctx, tx, user, *app, jobs.Skipped, "")
		case req.Decision == "approve" && kind == "submit_application":
			err = moveApplication(ctx, tx, user, *app, jobs.ReadyToSubmit)
		default:
			if req.Decision == "approve" {
				// Only the versioned answers carry edits; application.package remains the draft.
				_, err = tx.Exec(ctx, `UPDATE packages SET answers = (
					SELECT jsonb_agg(CASE WHEN x->>'field'=$2 THEN x || jsonb_build_object('value',$3::text,'source','verified_fact') ELSE x END ORDER BY ord)
					FROM jsonb_array_elements(answers) WITH ORDINALITY AS item(x,ord))
					WHERE application_id=$1 AND version=(SELECT MAX(version) FROM packages WHERE application_id=$1)`, *app, field, req.Answer)
				if err != nil {
					return err
				}
			}
			err = advanceIfResolved(ctx, tx, user, *app)
		}
		if err != nil {
			return err
		}
	}
	_, err = events.Append(ctx, tx, user, "approval.resolved", "approval", id, map[string]apigen.ApprovalDecision{"decision": req.Decision})
	return err
}

// learnsFromEdit keeps private answers out of feedback memory: identity, links, pay,
// sponsorship and work authorization say nothing about taste, and are not sent to a model for distilling.
func learnsFromEdit(category string) bool {
	switch category {
	case "identity", "link", "resume", "salary_expected", "sponsorship", "work_authorization", "submit":
		return false
	}
	return true
}

// Even a skipped final ask releases an awaiting application to ready_to_submit.
func advanceIfResolved(ctx context.Context, q store.Querier, user, app string) error {
	tag, err := q.Exec(ctx, `UPDATE applications SET status='ready_to_submit', updated_at=now()
		WHERE id=$1 AND user_id=$2 AND status='awaiting_approval'
		AND NOT EXISTS (SELECT 1 FROM approvals WHERE application_id=$1 AND state='pending')`, app, user)
	if err != nil || tag.RowsAffected() == 0 {
		return err
	}
	return applicationUpdated(ctx, q, user, app, map[string]string{"status": "ready_to_submit"})
}
