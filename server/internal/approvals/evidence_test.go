package approvals

import (
	"testing"
	"time"
)

func TestClassifyEvidence(t *testing.T) {
	for _, tc := range []struct {
		clicked bool
		page    string
		seconds int
		kind    string
	}{
		{true, "Thank you for applying to Acme.", 5, "confirmation_page"},
		{false, "we've received your application", 0, "confirmation_page"},
		{false, "Job application form", 200, "abandon"},
		{true, "Redirecting...", 10, "submit_clicked_no_confirmation"},
		{true, "Redirecting...", 59, "submit_clicked_no_confirmation"},
		{true, "Redirecting...", 60, "submit_clicked_no_confirmation"},
		{true, "Redirecting...", 600, "submit_clicked_no_confirmation"},
	} {
		if got := ClassifyEvidence(tc.clicked, tc.page, time.Duration(tc.seconds)*time.Second); got != tc.kind {
			t.Errorf("ClassifyEvidence(%v, %q, %ds) = %q, want %q", tc.clicked, tc.page, tc.seconds, got, tc.kind)
		}
	}
}
