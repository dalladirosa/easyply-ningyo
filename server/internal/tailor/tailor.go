package tailor

import (
	"context"
	"encoding/json"
	"errors"
	"fmt"
	"slices"
	"strings"
	"time"

	"github.com/dalladirosa/easyply-ningyo/server/internal/ai"
	"github.com/dalladirosa/easyply-ningyo/server/internal/apperr"
)

const (
	// MaxPostChars caps the job post sent to the model; longer posts are cut.
	MaxPostChars   = 20_000
	maxStringChars = 500
	callTimeout    = 120 * time.Second
	summary        = "Summary"
)

var headings = [...]string{summary, "Experience", "Skills", "Education"}

var (
	ErrEmptyPost = errors.New("this job has no description to tailor a CV from")
	ErrNoFacts   = errors.New("your profile is empty: import your CV first")
	ErrBadOutput = errors.New("the model's answer was not usable: prepare again to retry")
)

// Citable are the facts a CV line may cite: not contact details, which only the PDF
// header uses.
func Citable(facts []Fact) []Fact {
	return slices.DeleteFunc(slices.Clone(facts), func(f Fact) bool { return isContact(f.Kind) })
}

func isContact(kind string) bool { return kind == "contact" || kind == "link" || kind == "location" }

// Tailor runs one tailor call, the never-invent check and one verifier call. facts are
// the whole profile (LoadFacts); contact facts are left out.
func Tailor(ctx context.Context, model ai.Provider, post string, facts []Fact) (Result, error) {
	if runes := []rune(post); len(runes) > MaxPostChars {
		post = string(runes[:MaxPostChars])
	}
	post = stripDelimiters(post)
	if strings.TrimSpace(post) == "" {
		return Result{}, ErrEmptyPost
	}
	facts = Citable(facts)
	if !slices.ContainsFunc(facts, func(f Fact) bool { return f.Kind != "not_true" }) {
		return Result{}, ErrNoFacts
	}
	raw, err := complete(ctx, model, tailorSystem, tailorPrompt(post, facts))
	if err != nil {
		return Result{}, err
	}
	reqs, draft, err := parseDraft(raw, facts)
	if err != nil {
		return Result{}, err
	}
	checked, removed := Check(draft, facts, reqs)
	if lines := checked.Lines(); len(lines) > 0 {
		raw, err := complete(ctx, model, verifySystem, verifyPrompt(checked, facts))
		if err != nil {
			return Result{}, err
		}
		flagged, err := flaggedTexts(raw, lines)
		if err != nil {
			return Result{}, err
		}
		verified, byVerifier := RemoveLines(checked, flagged)
		// A role line the verifier removed must not leave its bullets under the role above.
		var misplaced []Removed
		checked, misplaced = checkPlacement(draft, verified, facts)
		removed = append(append(removed, byVerifier...), misplaced...)
	}
	return Result{Requirements: reqs, CV: checked, Removed: removed}, nil
}

func complete(ctx context.Context, model ai.Provider, system, user string) (string, error) {
	ctx, cancel := context.WithTimeout(ctx, callTimeout)
	defer cancel()
	c, err := model.Complete(ctx, system, user)
	if err != nil {
		return "", fmt.Errorf("tailor: %w", err)
	}
	return c.Text, nil
}

// Message is what the user reads when tailoring failed.
func Message(err error) string {
	var e *apperr.Error
	switch {
	case errors.Is(err, ErrEmptyPost), errors.Is(err, ErrNoFacts), errors.Is(err, ErrBadOutput):
		return err.Error()
	case errors.Is(err, context.DeadlineExceeded):
		return "the model took too long: prepare again to retry"
	case errors.As(err, &e) && e.Kind == apperr.Validation:
		return e.Message
	}
	return "the model call failed: prepare again to retry"
}

// clean makes one line of text: newlines and runs of whitespace become single spaces, so
// model text cannot fake prompt structure or break the PDF.
func clean(s string) string {
	s = strings.Join(strings.Fields(s), " ")
	if runes := []rune(s); len(runes) > maxStringChars {
		s = string(runes[:maxStringChars])
	}
	return s
}

// object decodes the JSON object in a reply that may wrap it in a code fence or prose.
func object(reply string, v any) error {
	first, last := strings.IndexByte(reply, '{'), strings.LastIndexByte(reply, '}')
	if first < 0 || last < first || json.Unmarshal([]byte(reply[first:last+1]), v) != nil {
		return ErrBadOutput
	}
	return nil
}

type rawLine struct {
	Text    *string  `json:"text"`
	FactIDs *[]int64 `json:"fact_ids"`
}

// lines drops lines whose text is empty; a missing field is bad output.
func lines(raw *[]rawLine) ([]Line, error) {
	if raw == nil {
		return nil, ErrBadOutput
	}
	var out []Line
	for _, l := range *raw {
		if l.Text == nil || l.FactIDs == nil {
			return nil, ErrBadOutput
		}
		if text := clean(*l.Text); text != "" {
			out = append(out, Line{Text: text, FactIDs: *l.FactIDs})
		}
	}
	return out, nil
}

func heading(raw string) string {
	for _, h := range headings {
		if strings.EqualFold(h, strings.TrimSpace(raw)) {
			return h
		}
	}
	return ""
}

// parseDraft reads the model's first answer. A Summary section joins the summary; other
// unknown headings are dropped. Requirement ids only count when they name a fact the
// person can claim.
func parseDraft(raw string, facts []Fact) ([]Requirement, CV, error) {
	var v struct {
		Requirements *[]rawLine `json:"requirements"`
		Summary      *[]rawLine `json:"summary"`
		Sections     *[]struct {
			Heading *string    `json:"heading"`
			Lines   *[]rawLine `json:"lines"`
		} `json:"sections"`
	}
	if err := object(raw, &v); err != nil {
		return nil, CV{}, err
	}
	reqLines, err := lines(v.Requirements)
	if err != nil {
		return nil, CV{}, err
	}
	var cv CV
	if cv.Summary, err = lines(v.Summary); err != nil {
		return nil, CV{}, err
	}
	if v.Sections == nil {
		return nil, CV{}, ErrBadOutput
	}
	for _, s := range *v.Sections {
		if s.Heading == nil {
			return nil, CV{}, ErrBadOutput
		}
		ls, err := lines(s.Lines)
		if err != nil {
			return nil, CV{}, err
		}
		switch h := heading(clean(*s.Heading)); h {
		case "":
		case summary:
			cv.Summary = append(cv.Summary, ls...)
		default:
			cv.Sections = append(cv.Sections, Section{Heading: h, Lines: ls})
		}
	}
	claimable := func(id int64) bool {
		f := find(facts, id)
		return f != nil && f.Kind != "not_true"
	}
	reqs := make([]Requirement, len(reqLines))
	for i, l := range reqLines {
		reqs[i] = Requirement{Text: l.Text, CoveredBy: slices.DeleteFunc(l.FactIDs, func(id int64) bool { return !claimable(id) })}
	}
	return reqs, cv, nil
}

// flaggedTexts is the exact text of each line the verifier flagged by number; an unknown
// number is bad output.
func flaggedTexts(raw string, lines []Line) ([]string, error) {
	var v struct {
		Unsupported *[]int64 `json:"unsupported"`
	}
	if err := object(raw, &v); err != nil || v.Unsupported == nil {
		return nil, ErrBadOutput
	}
	var out []string
	for _, i := range *v.Unsupported {
		if i < 0 || i >= int64(len(lines)) {
			return nil, ErrBadOutput
		}
		out = append(out, lines[i].Text)
	}
	return out, nil
}
