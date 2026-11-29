package approvals

import (
	"context"
	"encoding/json"
	"strings"
	"time"

	"github.com/jackc/pgx/v5"

	"github.com/dalladirosa/easyply-ningyo/server/internal/ai"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/feedback"
)

type question struct {
	field, label string
	required     bool
}

var standardFields = []question{
	{"first_name", "First Name", true}, {"last_name", "Last Name", true}, {"email", "Email", true},
	{"phone", "Phone", true}, {"linkedin", "Linkedin", true}, {"github", "Github", true}, {"resume", "Resume", true},
}

// A nonempty list of named posting questions replaces (rather than extends) the
// standard set. Missing labels and required flags default to empty and false.
func formFields(raw json.RawMessage) []question {
	var list []any
	if json.Unmarshal(raw, &list) != nil {
		return standardFields
	}
	fields := make([]question, 0, len(list))
	for _, item := range list {
		obj, _ := item.(map[string]any)
		name, _ := obj["name"].(string)
		if name != "" {
			label, _ := obj["label"].(string)
			required, _ := obj["required"].(bool)
			fields = append(fields, question{name, label, required})
		}
	}
	if len(fields) == 0 {
		return standardFields
	}
	return fields
}

func classifyQuestion(q question) (string, apigen.Risk) {
	haystack := strings.ToLower(q.field + " " + q.label)
	for _, rule := range [...]struct {
		key, category string
		risk          apigen.Risk
	}{
		{"first_name", "identity", "low"}, {"last_name", "identity", "low"}, {"email", "identity", "low"}, {"phone", "identity", "low"},
		{"resume", "resume", "low"}, {"cover_letter", "cover_letter", "low"}, {"linkedin", "link", "low"},
		{"github", "link", "low"}, {"website", "link", "low"}, {"salary", "salary_expected", "sensitive"},
		{"visa", "sponsorship", "legal"}, {"sponsorship", "sponsorship", "legal"}, {"authorized", "work_authorization", "legal"},
		{"relocation", "relocation", "low"}, {"notice", "notice_period", "low"},
	} {
		if strings.Contains(haystack, rule.key) {
			return rule.category, rule.risk
		}
	}
	return "other", "sensitive"
}

type fact struct{ Kind, Text string }

func answerFromFacts(field, category string, facts []fact) *string {
	var contact *string
	for i := range facts {
		f := &facts[i]
		switch category {
		case "identity":
			if f.Kind == field || (f.Kind == "contact" && strings.Contains(field, "name")) {
				return &f.Text
			}
			if f.Kind == "contact" && contact == nil {
				contact = &f.Text
			}
		case "link":
			if f.Kind == "link" && strings.Contains(strings.ToLower(f.Text), field) {
				return &f.Text
			}
		}
	}
	return contact
}

// draftAnswers prefers facts, then saved answers (even for sensitive categories).
// Only unanswered required fields reach the model; failed completions leave an ask.
func (s *service) draftAnswers(ctx context.Context, user string, fields []question) ([]apigen.PackageAnswer, error) {
	rows, err := s.db.Query(ctx, `SELECT kind,text FROM career_facts WHERE user_id=$1 AND tombstone_key IS NULL`, user)
	if err != nil {
		return nil, err
	}
	facts, err := pgx.CollectRows(rows, pgx.RowToStructByPos[fact])
	if err != nil {
		return nil, err
	}
	rows, err = s.db.Query(ctx, `SELECT category,answer FROM saved_answers WHERE user_id=$1`, user)
	if err != nil {
		return nil, err
	}
	saved := make(map[string]string)
	var category, value string
	_, err = pgx.ForEachRow(rows, []any{&category, &value}, func() error {
		saved[category] = value
		return nil
	})
	if err != nil {
		return nil, err
	}
	var model ai.Provider
	var system, input string
	answers := make([]apigen.PackageAnswer, len(fields))
	for i, q := range fields {
		category, risk := classifyQuestion(q)
		a := apigen.PackageAnswer{Field: q.field, Label: q.label, Category: category, Risk: risk, Source: apigen.AnswerSourceNone}
		if hit := answerFromFacts(q.field, category, facts); hit != nil {
			a.Value, a.Source = hit, apigen.AnswerSourceVerifiedFact
		} else if answer, ok := saved[category]; ok {
			a.Value, a.Source = &answer, apigen.AnswerSourceSavedAnswer
		} else if q.required {
			if model == nil {
				model, err = s.models.ForUser(ctx, user, ai.Primary)
				if err != nil {
					return nil, err
				}
				if system, input, err = s.answerPrompt(ctx, user, facts); err != nil {
					return nil, err
				}
			}
			if a.Value = suggest(ctx, model, system, input, q); a.Value != nil {
				a.Source = apigen.AnswerSourceAiSuggestion
			}
		}
		answers[i] = a
	}
	return answers, nil
}

const answerSystem = `Answer a job application question from the profile. Return ONLY json {"answer":"<short answer or ''>","confidence":0-1}`

// answerPrompt is the system text and the profile every drafted answer shares: the user's
// writing voice on the system side, their approved preferences after the facts. Preferences
// shape style and taste only; the facts block alone is what an answer may claim.
func (s *service) answerPrompt(ctx context.Context, user string, facts []fact) (system, input string, err error) {
	system = answerSystem
	voice, err := s.models.Voice(ctx, s.db, user)
	if err != nil {
		return "", "", err
	}
	if voice != "" {
		system += "\nWrite in the applicant's voice — " + voice
	}
	var profile strings.Builder
	for i, f := range facts {
		if i != 0 {
			profile.WriteByte('\n')
		}
		profile.WriteString(f.Kind)
		profile.WriteString(": ")
		profile.WriteString(f.Text)
	}
	return feedback.Augment(ctx, s.db, user, system, profile.String())
}

func suggest(ctx context.Context, model ai.Provider, system, profile string, q question) *string {
	ctx, cancel := context.WithTimeout(ctx, 90*time.Second)
	defer cancel()
	out, err := model.Complete(ctx, system, "Question: "+q.label+"\nField: "+q.field+"\n\nProfile:\n"+profile)
	if err != nil {
		return nil
	}
	text := strings.TrimSpace(out.Text)
	for _, prefix := range [...]string{"```json", "```"} {
		if rest, ok := strings.CutPrefix(text, prefix); ok {
			if middle, ok := strings.CutSuffix(rest, "```"); ok {
				text = strings.TrimSpace(middle)
			}
			break
		}
	}
	var reply struct {
		Answer string `json:"answer"`
	}
	if json.Unmarshal([]byte(text), &reply) != nil || reply.Answer == "" {
		return nil
	}
	return &reply.Answer
}
