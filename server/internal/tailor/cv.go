// Package tailor tailors the profile to a job post: one tailor call, the deterministic
// "never invent" check (every kept line is backed by the profile facts it cites), one
// verifier call, and the CV as a text-only PDF.
package tailor

import (
	"context"
	"encoding/json"
	"fmt"

	"github.com/jackc/pgx/v5"

	"github.com/dalladirosa/easyply-ningyo/server/internal/factkey"
	"github.com/dalladirosa/easyply-ningyo/server/internal/store"
)

// Fact is a profile fact as the check sees it.
type Fact struct {
	ID   int64
	Kind string
	Text string
	// Org, Title and Dates are a role's metadata (bullets carry their role's too).
	Org, Title, Dates string
	// Role is a bullet's parent role, 0 when no role fact matches it.
	Role int64
	// Answers is the requirement a `told` fact answers, when recorded.
	Answers string
}

func (f *Fact) section() string { return factkey.Section(f.Kind) }

// Line is one CV line and the ids of the facts it claims to rest on.
type Line struct {
	Text    string  `json:"text"`
	FactIDs []int64 `json:"fact_ids"`
}

type Section struct {
	Heading string `json:"heading"`
	Lines   []Line `json:"lines"`
}

// CV holds no contact details: the PDF header always takes them from the profile.
type CV struct {
	Summary  []Line    `json:"summary"`
	Sections []Section `json:"sections"`
}

// Lines are every CV line in order: the summary, then each section's lines.
func (cv *CV) Lines() []Line {
	out := append([]Line(nil), cv.Summary...)
	for _, s := range cv.Sections {
		out = append(out, s.Lines...)
	}
	return out
}

type Requirement struct {
	Text      string  `json:"text"`
	CoveredBy []int64 `json:"covered_by"`
}

// Reason is why a line was removed.
type Reason string

const (
	NoFacts     Reason = "no_facts"
	UnknownFact Reason = "unknown_fact"
	NotTrueFact Reason = "not_true_fact"
	Number      Reason = "number"
	Name        Reason = "name"
	Verifier    Reason = "verifier"
	// Misplaced is a bullet not under a line of its own role.
	Misplaced Reason = "misplaced"
	// Outdated is a saved line its facts no longer back.
	Outdated Reason = "outdated"
)

// Removed is a line the checks took out. Detail is the offending raw number token
// ("45%"), the normalised name ("kubernetes") or the fact id, by reason.
type Removed struct {
	Text   string `json:"text"`
	Reason Reason `json:"reason"`
	Detail string `json:"detail,omitempty"`
}

// Result is what one tailoring produced; it is stored on the package as JSON.
type Result struct {
	Requirements []Requirement `json:"requirements"`
	CV           CV            `json:"cv"`
	Removed      []Removed     `json:"removed"`
}

// Current is a saved tailoring checked again against the profile as it is now.
type Current struct {
	// CV keeps the lines the profile still backs.
	CV CV
	// Removed are the saved removed lines plus any newly failing ones (as Outdated).
	Removed []Removed
	// Gaps are the requirements no fact meets that no answer covers either.
	Gaps []Requirement
	// Changes are LineChanges of CV.
	Changes [][]Change
	// Proofs counts the distinct facts CV cites.
	Proofs int
}

// Recheck checks the saved CV against facts (the whole profile, from LoadFacts), so a
// fact deleted or marked not true since tailoring no longer backs any line.
func (r *Result) Recheck(facts []Fact) Current {
	facts = Citable(facts)
	kept, now := Check(r.CV, facts, r.Requirements)
	c := Current{CV: kept, Removed: append([]Removed(nil), r.Removed...), Gaps: OpenGaps(r.Requirements, facts), Changes: LineChanges(kept, facts)}
	for _, l := range now {
		c.Removed = append(c.Removed, Removed{Text: l.Text, Reason: Outdated})
	}
	cited := make(map[int64]bool)
	for _, l := range kept.Lines() {
		for _, id := range l.FactIDs {
			cited[id] = true
		}
	}
	c.Proofs = len(cited)
	return c
}

// LoadFacts reads the user's live facts in profile order (section, then id) and links
// each bullet to its role: by role_ref (the role's match key), else by org.
func LoadFacts(ctx context.Context, q store.Querier, user string) ([]Fact, error) {
	rows, err := q.Query(ctx, `SELECT id, kind, text, role_meta, COALESCE(answers,'')
		FROM career_facts WHERE user_id=$1 AND deleted_at IS NULL ORDER BY section, id`, user)
	if err != nil {
		return nil, err
	}
	// A role's match key; for a bullet, the key of the role it names.
	var keys []string
	facts, err := pgx.CollectRows(rows, func(row pgx.CollectableRow) (Fact, error) {
		var f Fact
		var raw []byte
		if err := row.Scan(&f.ID, &f.Kind, &f.Text, &raw, &f.Answers); err != nil {
			return f, err
		}
		var m struct {
			Org     *string `json:"org"`
			Title   *string `json:"title"`
			Dates   *string `json:"dates"`
			RoleRef *string `json:"role_ref"`
		}
		if err := json.Unmarshal(raw, &m); err != nil {
			return f, fmt.Errorf("fact %d role_meta: %w", f.ID, err)
		}
		f.Org, f.Title, f.Dates = deref(m.Org), deref(m.Title), deref(m.Dates)
		key := ""
		switch {
		case f.Kind == "role":
			key = factkey.MatchKey("role", f.Text, m.Org)
		case f.Kind == "bullet" && m.RoleRef != nil:
			key = *m.RoleRef
		case f.Kind == "bullet" && m.Org != nil:
			key = factkey.MatchKey("role", "", m.Org)
		}
		keys = append(keys, key)
		return f, nil
	})
	if err != nil {
		return nil, err
	}
	roles := make(map[string]int64)
	for i, f := range facts {
		if f.Kind == "role" {
			roles[keys[i]] = f.ID
		}
	}
	for i := range facts {
		if facts[i].Kind == "bullet" && keys[i] != "" {
			facts[i].Role = roles[keys[i]]
		}
	}
	return facts, nil
}

func deref(s *string) string {
	if s == nil {
		return ""
	}
	return *s
}
