// Package evaluate scores discovered applications and queues qualifying drafts.
package evaluate

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"strings"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/dalladirosa/easyply-ningyo/server/internal/ai"
	"github.com/dalladirosa/easyply-ningyo/server/internal/events"
	"github.com/dalladirosa/easyply-ningyo/server/internal/feedback"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
	"github.com/dalladirosa/easyply-ningyo/server/internal/work"
)

// Service evaluates cards using the user's scout model and cached posting requirements.
type Service struct {
	db     *pgxpool.Pool
	events *events.Log
	queue  *work.Queue
	models *ai.Models
}

// New couples each evaluation with its event and any resulting preparation task.
func New(db *pgxpool.Pool, log *events.Log, queue *work.Queue, models *ai.Models) *Service {
	return &Service{db, log, queue, models}
}

type assessment struct {
	Score    uint8    `json:"score"`
	Eligible bool     `json:"eligible"`
	Reasons  []string `json:"reasons"`
}

func parseAssessment(reply string) assessment {
	var score struct {
		Score    *uint8   `json:"score"`
		Eligible *bool    `json:"eligible"`
		Reasons  []string `json:"reasons"`
	}
	if json.Unmarshal(objectIn(reply), &score) != nil || score.Score == nil || score.Eligible == nil {
		return assessment{Eligible: true, Reasons: []string{}}
	}
	if score.Reasons == nil {
		score.Reasons = []string{}
	}
	return assessment{min(*score.Score, 100), *score.Eligible, score.Reasons}
}

const scoreSystem = `Score how well the profile fits the job requirements, 0-100. eligible=false only for hard blockers (wrong domain, no work auth, seniority far off). Return ONLY JSON: {"score":75,"eligible":true,"reasons":["..."]} — max 3 reasons, each <12 words.`

func (s *Service) score(ctx context.Context, provider ai.Provider, user, title, company string, req requirements) (assessment, error) {
	rows, err := s.db.Query(ctx, `SELECT kind,text FROM career_facts WHERE user_id=$1 AND deleted_at IS NULL AND kind IN ('summary','skill','role') ORDER BY section,id LIMIT 60`, user)
	if err != nil {
		return assessment{}, err
	}
	var kind, text string
	var prompt strings.Builder
	prompt.WriteString("Profile:\n")
	first := true
	_, err = pgx.ForEachRow(rows, []any{&kind, &text}, func() error {
		if !first {
			prompt.WriteByte('\n')
		}
		first = false
		prompt.WriteString(kind)
		prompt.WriteString(": ")
		prompt.WriteString(text)
		return nil
	})
	if err != nil {
		return assessment{}, err
	}
	encoded, err := json.Marshal(req)
	if err != nil {
		return assessment{}, err
	}
	fmt.Fprintf(&prompt, "\n\nRole: %s at %s\nRequirements: %s", title, company, encoded)
	system, input, err := feedback.Augment(ctx, s.db, user, scoreSystem, prompt.String())
	if err != nil {
		return assessment{}, err
	}
	c, err := provider.Complete(ctx, system, input)
	if err != nil {
		return assessment{}, err
	}
	return parseAssessment(c.Text), nil
}

func (a *assessment) decision(req requirements, exclusions []string, visaNeeded bool) string {
	if visaNeeded && req.Visa != nil && !*req.Visa {
		a.Eligible = false
	}
	for _, excluded := range exclusions {
		for _, terms := range [][]string{req.Skills, req.Exclusions} {
			for _, term := range terms {
				if strings.EqualFold(excluded, term) {
					a.Eligible = false
				}
			}
		}
	}
	if !a.Eligible {
		a.Score = min(a.Score, 20)
		return "skipped"
	}
	if a.Score >= 65 {
		return "shortlisted"
	}
	return "evaluated"
}

// Run scores only discovered/evaluated cards. A newer board move wins even if it
// arrives while the model is answering. The score, event and draft task commit together.
func (s *Service) Run(ctx context.Context, t *work.Task) error {
	app := strings.TrimPrefix(t.Kind, "evaluate:")
	var payload struct {
		Predraft bool `json:"predraft"`
	}
	if err := json.Unmarshal(t.Payload, &payload); err != nil {
		return err
	}
	var job, title, company string
	err := s.db.QueryRow(ctx, `SELECT a.job_id::text,j.title,j.company FROM applications a JOIN jobs j ON j.id=a.job_id JOIN task_queue t ON t.id=$3
	WHERE a.id=$1 AND a.user_id=$2 AND a.status IN ('discovered','evaluated') AND (a.evaluated_at IS NULL OR a.evaluated_at<t.created_at)`, app, t.UserID, t.ID).Scan(&job, &title, &company)
	if errors.Is(err, pgx.ErrNoRows) {
		return nil
	}
	if err != nil {
		return err
	}
	provider, err := s.models.ForUser(ctx, t.UserID, ai.Scout)
	if err != nil {
		return err
	}
	req, err := s.requirements(ctx, provider, t.UserID, job)
	if err != nil {
		return err
	}
	score, err := s.score(ctx, provider, t.UserID, title, company, req)
	if err != nil {
		return err
	}
	err = store.InTx(ctx, s.db, func(tx pgx.Tx) error {
		var exclusions []string
		var visa, prepare bool
		err := tx.QueryRow(ctx, `SELECT ARRAY(SELECT jsonb_array_elements_text(CASE WHEN jsonb_typeof(exclusions)='array' THEN exclusions ELSE '[]' END)), COALESCE(visa_needed,false) OR COALESCE(policy->'visa_needed'='true'::jsonb,false), COALESCE(policy->>'autonomy'='prepare',false) FROM preferences WHERE user_id=$1`, t.UserID).Scan(&exclusions, &visa, &prepare)
		if err != nil && !errors.Is(err, pgx.ErrNoRows) {
			return err
		}
		next := score.decision(req, exclusions, visa)
		tag, err := tx.Exec(ctx, `UPDATE applications a SET score=$3,score_reasons=$4,status=$5,evaluated_at=now(),updated_at=now() FROM task_queue t WHERE a.id=$1 AND a.user_id=$2 AND t.id=$6 AND a.status IN ('discovered','evaluated') AND (a.evaluated_at IS NULL OR a.evaluated_at<t.created_at)`, app, t.UserID, int16(score.Score), score.Reasons, next, t.ID)
		if err != nil || tag.RowsAffected() == 0 {
			return err
		}
		if next == "shortlisted" && (payload.Predraft || prepare) {
			if _, err := s.queue.Enqueue(ctx, tx, t.UserID, "prepare:"+app, nil); err != nil {
				return err
			}
		}
		reason := "scored"
		if len(score.Reasons) > 0 {
			reason = score.Reasons[0]
		}
		_, err = events.Append(ctx, tx, t.UserID, "application.evaluated", "application", app, map[string]any{"score": score.Score, "eligible": score.Eligible, "status": next, "reasons": score.Reasons, "message": fmt.Sprintf("%s at %s: %d/100 — %s", title, company, score.Score, reason)})
		return err
	})
	if err == nil {
		s.events.Bus().Notify(t.UserID)
		s.queue.Wake()
	}
	return err
}
