package mail

import (
	"context"
	"encoding/json"
	"errors"
	"strings"
	"time"

	"github.com/dalladirosa/easyply-ningyo/server/internal/ai"
	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/feedback"
	"github.com/dalladirosa/easyply-ningyo/server/internal/jobs"
	"github.com/dalladirosa/easyply-ningyo/server/internal/notify"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
	"github.com/jackc/pgx/v5"
)

const classifyPrompt = `Classify an email about job applications. Return ONLY json:
{"intent":"<intent>","confidence":0-1,"company":"<employer name or ''>","role":"<job title or ''>","summary":"<=280 chars"}
intent is one of: application_confirmation|rejection|recruiter_response|assessment_invitation|interview_invitation|offer|job_opportunity|unrelated`

type classification struct {
	Intent, Company, Role, Summary string
	Confidence                     float64
}

func relevant(fields ...string) bool {
	for _, f := range fields {
		f = strings.ToLower(f)
		for _, word := range [...]string{"application", "interview", "position", "role", "recruit", "candidate", "offer", "assessment", "job", "hiring", "schedule"} {
			if strings.Contains(f, word) {
				return true
			}
		}
	}
	return false
}

func emailKind(intent string) string {
	switch intent {
	case "recruiter_response":
		return "recruiter"
	case "interview_invitation", "assessment_invitation":
		return "interview"
	case "rejection":
		return "rejection"
	case "unrelated":
		return "irrelevant"
	default:
		return "job"
	}
}

// classify consults the model outside the transaction. The classified_at guard serializes the
// decision and its effects even if an expired lease allows two workers to complete the model call.
func (s *Service) classify(ctx context.Context, t *work.Task) error {
	id := strings.TrimPrefix(t.Kind, "email_classify:")
	var sender, subject, snippet, body string
	err := s.Events.DB().QueryRow(ctx, `
		SELECT sender, subject, snippet, body FROM emails e JOIN email_connections c ON c.id=e.connection_id
		WHERE e.id=$1 AND c.user_id=$2 AND classified_at IS NULL`,
		id, t.UserID).Scan(&sender, &subject, &snippet, &body)
	if errors.Is(err, pgx.ErrNoRows) {
		return nil
	}
	if err != nil {
		return err
	}
	c := classification{Intent: "unrelated"}
	var score *int32
	reasons := map[string]string{}
	if relevant(sender, subject, snippet, body) {
		provider, err := s.Models.ForUser(ctx, t.UserID, ai.Scout)
		if err != nil {
			return err
		}
		modelCtx, cancel := context.WithTimeout(ctx, 2*time.Minute)
		defer cancel()
		out, err := provider.Complete(modelCtx, classifyPrompt, "From: "+sender+"\nSubject: "+subject+"\n\n"+body)
		if err != nil {
			return err
		}
		text := strings.TrimSpace(out.Text)
		if strings.HasPrefix(text, "```") && strings.HasSuffix(text, "```") {
			text = strings.TrimSuffix(strings.TrimPrefix(strings.TrimPrefix(text, "```"), "json"), "```")
		}
		var decoded struct {
			Intent                 *string
			Confidence             *float64
			Company, Role, Summary string
		}
		if err := json.Unmarshal([]byte(text), &decoded); err == nil && decoded.Intent != nil && decoded.Confidence != nil {
			c = classification{Intent: *decoded.Intent, Confidence: *decoded.Confidence, Company: decoded.Company, Role: decoded.Role, Summary: decoded.Summary}
		} else {
			c.Summary = snippet
		}
		percent := int32(c.Confidence * 100)
		score = &percent
		reasons = map[string]string{"company": c.Company, "role": c.Role, "intent": c.Intent}
	}
	err = store.InTx(ctx, s.Events.DB(), func(tx pgx.Tx) error {
		tag, err := tx.Exec(ctx, `
			UPDATE emails SET kind=$2, match_score=$3, match_reasons=$4, classified_at=now()
			WHERE id=$1 AND classified_at IS NULL`, id, emailKind(c.Intent), score, reasons)
		if err != nil || tag.RowsAffected() == 0 || c.Confidence < 0.75 {
			return err
		}
		return s.applyIntent(ctx, tx, t.UserID, id, sender, c)
	})
	if err == nil {
		s.Events.Bus().Notify(t.UserID)
		s.Queue.Wake()
	}
	return err
}

func (s *Service) applyIntent(ctx context.Context, tx pgx.Tx, user, email, sender string, c classification) error {
	var apps []string
	if c.Company != "" && (c.Intent == "application_confirmation" || c.Intent == "rejection" || c.Intent == "interview_invitation") {
		rows, err := tx.Query(ctx, `
			SELECT a.id::text FROM applications a JOIN jobs j ON j.id=a.job_id
			WHERE a.user_id=$1 AND j.company ILIKE '%' || $2 || '%'
			  AND a.status NOT IN ('rejected','skipped','closed','withdrawn')
			ORDER BY a.updated_at DESC LIMIT 5`, user, c.Company)
		if err != nil {
			return err
		}
		apps, err = pgx.CollectRows(rows, pgx.RowTo[string])
		if err != nil {
			return err
		}
	}
	transition := func(app string, status jobs.Status) error {
		var before jobs.Status
		if err := tx.QueryRow(ctx, `SELECT status FROM applications WHERE id=$1 AND user_id=$2`, app, user).Scan(&before); err != nil {
			return err
		}
		changed, err := jobs.SetStatus(ctx, tx, user, app, status)
		if err != nil || !changed {
			return err
		}
		if _, err := events.Append(ctx, tx, user, "application.updated", "application", app, map[string]string{"status": string(status), "via": "email", "email": email}); err != nil {
			return err
		}
		// Only the outcome and the job reach feedback memory, never the email's text.
		if before != status && (status == jobs.Rejected || status == jobs.Interview) {
			return feedback.RecordOutcome(ctx, tx, user, app, string(status))
		}
		return nil
	}
	alert := func(kind, title, body string, priority int) error {
		_, err := notify.Append(ctx, tx, user, notify.Notification{Kind: kind, Title: title, Body: body, Priority: priority, EntityKind: "email", EntityID: email})
		return err
	}
	title := c.Role
	if title == "" {
		title = c.Company
	}
	switch c.Intent {
	case "application_confirmation":
		if len(apps) == 1 {
			return transition(apps[0], jobs.Submitted)
		}
		if len(apps) > 1 {
			return alert("email_review", "Is this email about "+title+"?", "From "+sender+": "+c.Summary, 1)
		}
	case "rejection":
		if len(apps) == 1 {
			return transition(apps[0], jobs.Rejected)
		}
	case "interview_invitation":
		if _, err := tx.Exec(ctx, `INSERT INTO interviews(user_id,email_id,company,role,location) VALUES ($1,$2,$3,$4,'')`, user, email, c.Company, c.Role); err != nil {
			return err
		}
		if len(apps) > 0 {
			if err := transition(apps[0], jobs.Interview); err != nil {
				return err
			}
		}
		return alert("interview", "Interview invitation — "+title, c.Company+": open to see the proposed times.", 2)
	case "job_opportunity":
		job, _, err := jobs.Upsert(ctx, tx, user, jobs.Posting{Source: "email", Title: c.Role, Company: c.Company, Description: c.Summary})
		if err != nil {
			return err
		}
		app, err := jobs.OpenApplication(ctx, tx, user, job)
		if err != nil {
			return err
		}
		_, err = s.Queue.Enqueue(ctx, tx, user, "evaluate:"+app, nil)
		return err
	case "recruiter_response":
		company := c.Company
		if company == "" {
			company = sender
		}
		return alert("recruiter", "Recruiter reply — "+company, c.Summary, 1)
	}
	return nil
}
