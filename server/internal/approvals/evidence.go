package approvals

import (
	"strings"
	"time"
)

// ClassifyEvidence returns the wire decision for a hosted form. Confirmation text wins
// even without a click. A click alone is unconfirmed both inside and after the caller's
// 60-second grace period; the caller decides when to stop polling and send evidence.
func ClassifyEvidence(clicked bool, page string, _ time.Duration) string {
	text := strings.ToLower(page)
	for _, phrase := range [...]string{
		"thank you for applying", "application has been received", "application received",
		"application submitted", "we've received your application", "we have received your application",
		"your application was submitted",
	} {
		if strings.Contains(text, phrase) {
			return "confirmation_page"
		}
	}
	if clicked {
		return "submit_clicked_no_confirmation"
	}
	return "abandon"
}
