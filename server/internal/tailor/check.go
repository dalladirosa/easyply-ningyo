package tailor

import (
	"slices"
	"strconv"
	"strings"
	"unicode"
	"unicode/utf8"

	"github.com/dalladirosa/easyply-ningyo/server/internal/factkey"
)

// minRequirementWord: shorter requirement words are too common to count as names.
const minRequirementWord = 3

// Check removes every line that claims something its cited facts do not support, then
// every bullet not under its own role (checkPlacement). Words of the job's requirements
// count as names when they appear in a line.
func Check(cv CV, facts []Fact, reqs []Requirement) (CV, []Removed) {
	checked, removed := filterCV(cv, func(l Line) *Removed { return verdict(l, facts, reqs) })
	placed, misplaced := checkPlacement(cv, checked, facts)
	return placed, append(removed, misplaced...)
}

// RemoveLines removes the lines a verifier flagged (matched by normalised text).
func RemoveLines(cv CV, texts []string) (CV, []Removed) {
	flagged := make([]string, len(texts))
	for i, t := range texts {
		flagged[i] = factkey.Normalise(t)
	}
	return filterCV(cv, func(l Line) *Removed {
		if slices.Contains(flagged, factkey.Normalise(l.Text)) {
			return &Removed{Reason: Verifier}
		}
		return nil
	})
}

// filterCV keeps the lines verdict passes; sections left empty are dropped.
func filterCV(cv CV, verdict func(Line) *Removed) (CV, []Removed) {
	var removed []Removed
	keep := func(lines []Line) []Line {
		var kept []Line
		for _, l := range lines {
			if r := verdict(l); r != nil {
				r.Text = l.Text
				removed = append(removed, *r)
				continue
			}
			kept = append(kept, l)
		}
		return kept
	}
	out := CV{Summary: keep(cv.Summary)}
	for _, s := range cv.Sections {
		if lines := keep(s.Lines); len(lines) > 0 {
			out.Sections = append(out.Sections, Section{Heading: s.Heading, Lines: lines})
		}
	}
	return out, removed
}

func find(facts []Fact, id int64) *Fact {
	for i := range facts {
		if facts[i].ID == id {
			return &facts[i]
		}
	}
	return nil
}

func verdict(line Line, facts []Fact, reqs []Requirement) *Removed {
	if len(line.FactIDs) == 0 {
		return &Removed{Reason: NoFacts}
	}
	var cited []*Fact
	for _, id := range line.FactIDs {
		f := find(facts, id)
		if f == nil {
			return &Removed{Reason: UnknownFact, Detail: strconv.FormatInt(id, 10)}
		}
		cited = append(cited, f)
	}
	for _, f := range cited {
		if f.Kind == "not_true" {
			return &Removed{Reason: NotTrueFact, Detail: strconv.FormatInt(f.ID, 10)}
		}
	}
	lineWords := tokens(line.Text)
	for i := range facts {
		f := &facts[i]
		if f.Kind != "not_true" {
			continue
		}
		words := contentWords(f.Text)
		if len(words) > 0 && !slices.ContainsFunc(words, func(w string) bool { return !slices.Contains(lineWords, w) }) {
			return &Removed{Reason: NotTrueFact, Detail: strconv.FormatInt(f.ID, 10)}
		}
	}
	lineForm := strings.Join(lineWords, " ")
	texts := citedTexts(cited, facts)
	supported := func(token string) bool {
		t := tokenForm(token)
		return t == "" || slices.ContainsFunc(texts, func(c string) bool { return hasPhrase(c, t) })
	}
	var words []string
	for _, w := range strings.Fields(line.Text) {
		if w = bareWord(w); w != "" {
			words = append(words, w)
		}
	}
	for _, w := range words {
		for _, n := range numberTokens(w) {
			if !supported(n) {
				return &Removed{Reason: Number, Detail: n}
			}
		}
	}
	var names []string
	for i, w := range words {
		if !hasDigit(w) && isNameWord(w, i == 0) {
			names = append(names, w)
		}
	}
	for _, f := range facts {
		if f.Kind == "skill" && !slices.Contains(line.FactIDs, f.ID) && hasPhrase(lineForm, tokenForm(f.Text)) {
			names = append(names, f.Text)
		}
	}
	for _, r := range reqs {
		for _, w := range contentWords(r.Text) {
			if utf8.RuneCountInString(w) >= minRequirementWord && slices.Contains(lineWords, w) {
				names = append(names, w)
			}
		}
	}
	for _, n := range names {
		if !supported(n) {
			return &Removed{Reason: Name, Detail: tokenForm(n)}
		}
	}
	return nil
}

// citedTexts is the token form of the cited facts' text, each role with its org, title
// and dates, and each bullet with its parent role's.
func citedTexts(cited []*Fact, facts []Fact) []string {
	var out []string
	for _, f := range cited {
		out = append(out, tokenForm(f.Text))
		role := f
		if f.Kind == "bullet" {
			role = find(facts, f.Role)
		}
		if role != nil && role.Kind == "role" {
			out = append(out, tokenForm(role.Org), tokenForm(role.Title), tokenForm(role.Dates))
		}
	}
	return out
}

// hasPhrase is a whole-word match of needle in hay (both in token form); an empty
// needle never matches.
func hasPhrase(hay, needle string) bool {
	return needle != "" && strings.Contains(" "+hay+" ", " "+needle+" ")
}

// bareWord is a word without surrounding punctuation or a possessive 's.
func bareWord(word string) string {
	w := strings.Trim(word, ",;:()[]{}\"'!?.\u2018\u2019\u201c\u201d")
	for _, suffix := range [...]string{"'s", "\u2019s"} {
		if rest, ok := strings.CutSuffix(w, suffix); ok {
			return rest
		}
	}
	return w
}

func hasDigit(word string) bool {
	return strings.ContainsFunc(word, func(r rune) bool { return r >= '0' && r <= '9' })
}

// numberTokens are digit runs as written, and spelled-out number words (each hyphenated
// part on its own).
func numberTokens(word string) []string {
	if hasDigit(word) {
		return []string{word}
	}
	var out []string
	for _, p := range strings.FieldsFunc(word, func(r rune) bool { return !factkey.Alphanumeric(r) }) {
		lower := strings.ToLower(p)
		if slices.Contains(numberWords, lower) || strings.HasSuffix(lower, "fold") {
			out = append(out, p)
		}
	}
	return out
}

// isNameWord: a capital, an inner capital or `+#./` marks a name. The first word is
// exempt only when it is a common lead word.
func isNameWord(word string, first bool) bool {
	if first && slices.Contains(leadWords, strings.ToLower(word)) {
		return false
	}
	head, size := utf8.DecodeRuneInString(word)
	if size == 0 {
		return false
	}
	return unicode.IsUpper(head) || strings.ContainsFunc(word[size:], func(r rune) bool {
		return unicode.IsUpper(r) || strings.ContainsRune("+#./", r)
	})
}

// Change is how a CV line differs from the profile.
type Change string

const (
	Same     Change = "same"
	Reworded Change = "reworded"
	Moved    Change = "moved"
)

// LineChanges is, per section (the summary is section 0), per line: how the line
// differs from the profile.
func LineChanges(cv CV, facts []Fact) [][]Change {
	out := [][]Change{changes(cv.Summary, facts)}
	for _, s := range cv.Sections {
		out = append(out, changes(s.Lines, facts))
	}
	return out
}

func changes(lines []Line, facts []Fact) []Change {
	out := make([]Change, len(lines))
	for rank, l := range lines {
		out[rank] = lineChange(l, rank, facts)
	}
	return out
}

func lineChange(line Line, rank int, facts []Fact) Change {
	if len(line.FactIDs) != 1 {
		return Reworded
	}
	fact := find(facts, line.FactIDs[0])
	if fact == nil || factkey.Normalise(line.Text) != factkey.Normalise(fact.Text) {
		return Reworded
	}
	i := 0
	for _, f := range facts {
		if f.section() != fact.section() {
			continue
		}
		if f.ID == fact.ID {
			break
		}
		i++
	}
	if i == rank {
		return Same
	}
	return Moved
}

// isGap: no cited id names a fact in the profile.
func (r *Requirement) isGap(facts []Fact) bool {
	return !slices.ContainsFunc(r.CoveredBy, func(id int64) bool { return find(facts, id) != nil })
}

// OpenGaps are the gaps not answered before: no told or not-true fact asks the same
// thing (see sameAsk).
func OpenGaps(reqs []Requirement, facts []Fact) []Requirement {
	var out []Requirement
	for _, r := range reqs {
		if r.isGap(facts) && !answered(r, facts) {
			out = append(out, r)
		}
	}
	return out
}

func answered(r Requirement, facts []Fact) bool {
	for _, f := range facts {
		switch f.Kind {
		case "told":
			// Older answers have no `answers`; their text began with the requirement.
			ask := f.Answers
			if ask == "" {
				ask = f.Text
			}
			if sameAsk(ask, r.Text) {
				return true
			}
		case "not_true":
			if sameAsk(f.Text, r.Text) {
				return true
			}
		}
	}
	return false
}
