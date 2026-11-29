package tailor

import (
	"slices"

	"github.com/dalladirosa/easyply-ningyo/server/internal/factkey"
)

// In Experience, a bullet line belongs right under a line of its own role.

func isExperience(s Section) bool { return factkey.Normalise(s.Heading) == "experience" }

// roles are the roles a line cites.
func roles(line Line, facts []Fact) []int64 {
	var out []int64
	for _, f := range facts {
		if f.Kind == "role" && slices.Contains(line.FactIDs, f.ID) {
			out = append(out, f.ID)
		}
	}
	return out
}

// parents are the roles of the bullets a line cites (bullets matching no role have none).
func parents(line Line, facts []Fact) []int64 {
	var out []int64
	for _, f := range facts {
		if f.Kind == "bullet" && f.Role != 0 && slices.Contains(line.FactIDs, f.ID) {
			out = append(out, f.Role)
		}
	}
	return out
}

// hasRoleLines: did the model write any role line in Experience? If not, there is
// nothing to misplace against.
func hasRoleLines(cv CV, facts []Fact) bool {
	for _, s := range cv.Sections {
		if isExperience(s) && slices.ContainsFunc(s.Lines, func(l Line) bool { return len(roles(l, facts)) > 0 }) {
			return true
		}
	}
	return false
}

func place(lines []Line, facts []Fact, removed *[]Removed) []Line {
	var current []int64
	var out []Line
	for _, l := range lines {
		if own := roles(l, facts); len(own) > 0 {
			current = own
		}
		if !slices.ContainsFunc(parents(l, facts), func(p int64) bool { return !slices.Contains(current, p) }) {
			out = append(out, l)
		} else {
			*removed = append(*removed, Removed{Text: l.Text, Reason: Misplaced})
		}
	}
	return out
}

// checkPlacement removes Experience bullet lines not under a line of their own role,
// when the model's original CV had role lines there. Run it on what the other checks kept.
func checkPlacement(original, kept CV, facts []Fact) (CV, []Removed) {
	if !hasRoleLines(original, facts) {
		return kept, nil
	}
	var removed []Removed
	out := CV{Summary: kept.Summary}
	for _, s := range kept.Sections {
		if isExperience(s) {
			s = Section{Heading: s.Heading, Lines: place(s.Lines, facts, &removed)}
		}
		if len(s.Lines) > 0 {
			out.Sections = append(out.Sections, s)
		}
	}
	return out, removed
}
