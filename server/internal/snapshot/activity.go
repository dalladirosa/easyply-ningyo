package snapshot

import (
	"context"
	"encoding/json"
	"fmt"
	"strings"

	"github.com/jackc/pgx/v5"

	"github.com/dalladirosa/easyply-ningyo/server/internal/apigen"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
)

// activity is the island's Recent list: the newest events, each with a sentence a person
// can read. An event that carries its own `message` keeps it; the rest are described from
// their kind, payload and, for application events, the job they belong to.
func activity(ctx context.Context, q store.Querier, user string) ([]apigen.ActivityItem, error) {
	rows, err := q.Query(ctx, `SELECT e.seq, e.created_at, e.kind, e.payload,
		CASE WHEN e.entity_kind='application' AND e.entity_id ~* '^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$' THEN e.entity_id END,
		COALESCE(j.company,''), COALESCE(j.title,'')
		FROM events e
		LEFT JOIN applications a ON e.entity_kind='application' AND a.user_id=e.user_id AND a.id::text=e.entity_id
		LEFT JOIN jobs j ON j.id=a.job_id
		WHERE e.user_id=$1 ORDER BY e.seq DESC LIMIT 20`, user)
	if err != nil {
		return nil, err
	}
	return pgx.CollectRows(rows, func(r pgx.CollectableRow) (apigen.ActivityItem, error) {
		var a apigen.ActivityItem
		var payload []byte
		var company, title string
		if err := r.Scan(&a.ID, &a.At, &a.Kind, &payload, &a.ApplicationID, &company, &title); err != nil {
			return a, err
		}
		a.Message = describe(a.Kind, payload, company, title)
		return a, nil
	})
}

// stageNames are the wire statuses as the tracker names them.
var stageNames = map[string]string{
	"discovered": "Discovered", "evaluated": "Scored", "shortlisted": "Shortlisted",
	"preparing": "Preparing", "prepared": "Prepared", "awaiting_approval": "Needs you",
	"ready_to_submit": "Ready to submit", "submitting": "Submitting", "manual_handoff": "Manual handoff",
	"submitted": "Applied", "unconfirmed": "Applied (unconfirmed)", "assessment": "Screening",
	"interview": "Interview", "offer": "Offer", "rejected": "Rejected", "withdrawn": "Withdrawn",
	"skipped": "Skipped", "closed": "Closed", "failed": "Failed", "needs_review": "Needs review",
}

func describe(kind string, raw []byte, company, title string) string {
	var p map[string]any
	_ = json.Unmarshal(raw, &p) // null or malformed payloads describe from the kind alone
	str := func(k string) string { s, _ := p[k].(string); return strings.TrimSpace(s) }
	if m := str("message"); m != "" {
		return m
	}
	who := strings.Join(nonEmpty(company, title), " · ")
	if who == "" {
		who = strings.Join(nonEmpty(str("company"), str("title")), " · ")
	}
	if who == "" {
		who = "An application"
	}
	switch kind {
	case "application.updated":
		stage := stageNames[str("status")]
		switch {
		case stage == "":
			return who + " updated"
		case str("via") == "email":
			return fmt.Sprintf("%s replied: %s", who, stage)
		default:
			return fmt.Sprintf("%s → %s", who, stage)
		}
	case "approval.resolved":
		return "Answered a question for an application"
	case "agent.paused":
		if paused, ok := p["paused"].(bool); ok && !paused {
			return "Agent resumed"
		}
		return "Agent paused"
	case "discovery.finished":
		n, _ := p["new"].(float64)
		return fmt.Sprintf("Job sweep done: %d new %s", int(n), plural(int(n), "role", "roles"))
	case "source.error":
		return "Couldn't read a watched board" + suffix(str("ats"))
	case "job.fetched":
		return "Read a job post"
	case "deadline.reminder":
		return "A question is waiting for your answer"
	case "feedback.note_added":
		return "WorkCat learned something; review it in Career Memory"
	case "integration.connected":
		return "Gmail connected"
	case "notification":
		if t := str("title"); t != "" {
			return t
		}
	}
	// An unknown kind: "job.closed" reads as "Job closed".
	words := strings.NewReplacer(".", " ", "_", " ").Replace(kind)
	if words == "" {
		return "Activity"
	}
	return strings.ToUpper(words[:1]) + words[1:]
}

func nonEmpty(parts ...string) []string {
	var out []string
	for _, s := range parts {
		if s != "" {
			out = append(out, s)
		}
	}
	return out
}

func plural(n int, one, many string) string {
	if n == 1 {
		return one
	}
	return many
}

func suffix(s string) string {
	if s == "" {
		return ""
	}
	return " (" + s + ")"
}
