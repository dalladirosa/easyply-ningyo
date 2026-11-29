// Package jobs owns postings (`jobs`) and their board cards (`applications`).
//
// This file is the small core other features call (discovery, mail matching, approvals);
// keep its signatures stable. Board listing, Quick Log and the routes live beside it.
package jobs

import (
	"context"
	"strings"
	"unicode"

	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
)

// Status is an application's pipeline state, stored as this snake_case text.
type Status string

const (
	Discovered       Status = "discovered"
	Evaluated        Status = "evaluated"
	Shortlisted      Status = "shortlisted"
	Preparing        Status = "preparing"
	AwaitingApproval Status = "awaiting_approval"
	Prepared         Status = "prepared"
	ReadyToSubmit    Status = "ready_to_submit"
	Submitting       Status = "submitting"
	Submitted        Status = "submitted"
	Unconfirmed      Status = "unconfirmed"
	ManualHandoff    Status = "manual_handoff"
	Assessment       Status = "assessment"
	Interview        Status = "interview"
	Offer            Status = "offer"
	Rejected         Status = "rejected"
	Skipped          Status = "skipped"
	Failed           Status = "failed"
	NeedsReview      Status = "needs_review"
	Withdrawn        Status = "withdrawn"
	Closed           Status = "closed"
)

// Statuses lists every status in pipeline order.
var Statuses = []Status{Discovered, Evaluated, Shortlisted, Preparing, AwaitingApproval, Prepared,
	ReadyToSubmit, Submitting, Submitted, Unconfirmed, ManualHandoff, Assessment, Interview, Offer,
	Rejected, Skipped, Failed, NeedsReview, Withdrawn, Closed}

// ParseStatus maps stored text to a Status; unknown text degrades to NeedsReview.
func ParseStatus(s string) Status {
	for _, st := range Statuses {
		if string(st) == s {
			return st
		}
	}
	return NeedsReview
}

// Posting is what a source adapter or mail match found.
type Posting struct {
	Source      string // greenhouse|lever|ashby|url|email|demo
	ExternalID  string // "" when the source has no stable id
	Title       string
	Company     string
	Location    string // "" when unknown
	URL         string
	Description string
}

// Upsert stores a posting, deduped on (user, match key), and returns its id and whether
// it was new. An existing posting only has its seen_at refreshed.
func Upsert(ctx context.Context, q store.Querier, user string, p Posting) (id string, inserted bool, err error) {
	err = q.QueryRow(ctx,
		`INSERT INTO jobs (user_id, source, external_id, title, company, location, url, description, match_key)
		 VALUES ($1, $2, NULLIF($3, ''), $4, $5, NULLIF($6, ''), $7, $8, $9)
		 ON CONFLICT (user_id, match_key) DO UPDATE SET seen_at = now()
		 RETURNING id::text, (xmax = 0)`,
		user, p.Source, p.ExternalID, p.Title, p.Company, p.Location, p.URL, p.Description,
		MatchKey(p.Title, p.Company, p.URL)).Scan(&id, &inserted)
	return id, inserted, err
}

// MatchKey is a posting's dedupe key: its normalised URL, else company and title.
func MatchKey(title, company, url string) string {
	if u := strings.ToLower(strings.TrimRight(url, "/")); u != "" {
		return "url:" + u
	}
	return "tc:" + norm(company) + "|" + norm(title)
}

// norm lowercases and collapses every run of non-alphanumerics into one space.
func norm(s string) string {
	return strings.Join(strings.FieldsFunc(strings.ToLower(s), func(r rune) bool {
		return !unicode.IsLetter(r) && !unicode.IsNumber(r)
	}), " ")
}

// OpenApplication finds or creates the card for a job (idempotent per user and job).
func OpenApplication(ctx context.Context, q store.Querier, user, job string) (string, error) {
	var id string
	err := q.QueryRow(ctx,
		`INSERT INTO applications (user_id, job_id) VALUES ($1, $2)
		 ON CONFLICT (user_id, job_id) DO UPDATE SET updated_at = applications.updated_at
		 RETURNING id::text`, user, job).Scan(&id)
	return id, err
}

// SetStatus moves an application; false when it is not the user's.
func SetStatus(ctx context.Context, q store.Querier, user, app string, status Status) (bool, error) {
	tag, err := q.Exec(ctx,
		`UPDATE applications SET status = $3, updated_at = now() WHERE id = $1 AND user_id = $2`,
		app, user, string(status))
	return tag.RowsAffected() > 0, err
}
