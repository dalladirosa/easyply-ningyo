package evaluate

import "testing"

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
