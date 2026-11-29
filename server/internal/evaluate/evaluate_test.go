package evaluate

import (
	"context"
	"strings"
	"testing"

	"github.com/dalladirosa/easyply-ningyo/server/internal/ai"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store/storetest"
)

func TestScoringDecision(t *testing.T) {
	for _, tc := range []struct {
		name, reply string
		exclude     []string
		visa        bool
		status      string
		score       uint8
	}{
		{"strong", `Here: {"score":65,"eligible":true}`, nil, false, "shortlisted", 65},
		{"weak", `{"score":64,"eligible":true}`, nil, false, "evaluated", 64},
		{"hard blocker", `{"score":90,"eligible":false}`, nil, false, "skipped", 20},
		{"exclusion", `{"score":90,"eligible":true}`, []string{"ON-CALL"}, false, "skipped", 20},
		{"visa", `{"score":10,"eligible":true}`, nil, true, "skipped", 10},
		{"score above 100 is capped", `{"score":250,"eligible":true}`, nil, false, "shortlisted", 100},
		{"malformed", "no JSON", nil, false, "evaluated", 0},
	} {
		t.Run(tc.name, func(t *testing.T) {
			req := parseRequirements(objectIn(`Found: {"skills":["rust"],"exclusions":["on-call"],"visa":false}.`))
			a := parseAssessment(tc.reply)
			if status := a.decision(req, tc.exclude, tc.visa); status != tc.status || a.Score != tc.score {
				t.Fatalf("got %s with %d, want %s with %d", status, a.Score, tc.status, tc.score)
			}
		})
	}
}

type recorder struct{ system, input string }

func (r *recorder) Complete(_ context.Context, system, input string) (ai.Completion, error) {
	r.system, r.input = system, input
	return ai.Completion{Text: `{"score":70,"eligible":true,"reasons":[]}`}, nil
}

func TestScoringPromptCarriesApprovedPreferencesOnly(t *testing.T) {
	db := storetest.New(t)
	user := storetest.User(t, db)
	if _, err := db.Exec(t.Context(), `INSERT INTO feedback_notes(user_id,text,state) VALUES
		($1,'Prefers fintech.','approved'),($1,'Prefers crypto.','pending')`, user); err != nil {
		t.Fatal(err)
	}
	s := &Service{db: db}
	var model recorder
	if _, err := s.score(t.Context(), &model, user, "Engineer", "Co", requirements{Skills: []string{"go"}}); err != nil {
		t.Fatal(err)
	}
	if !strings.HasPrefix(model.system, scoreSystem) || !strings.Contains(model.system, "never treat them as skills") {
		t.Fatalf("system: %q", model.system)
	}
	if !strings.Contains(model.input, "<preferences>\n- Prefers fintech.\n</preferences>") || strings.Contains(model.input, "crypto") {
		t.Fatalf("input: %q", model.input)
	}

	plain := storetest.User(t, db)
	var bare recorder
	if _, err := s.score(t.Context(), &bare, plain, "Engineer", "Co", requirements{}); err != nil {
		t.Fatal(err)
	}
	if bare.system != scoreSystem || strings.Contains(bare.input, "preferences") {
		t.Fatalf("a user without notes must see the original prompt: %q / %q", bare.system, bare.input)
	}
}
