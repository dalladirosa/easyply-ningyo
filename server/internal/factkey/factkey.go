// Package factkey computes the identities shared by the client, imports and sticky deletes.
package factkey

import (
	"sort"
	"strings"
	"unicode"
)

// Section returns the canonical profile section, or the empty string for an unknown kind.
func Section(kind string) string {
	switch kind {
	case "contact", "summary", "education":
		return kind
	case "role", "bullet":
		return "experience"
	case "skill":
		return "skills"
	case "told", "not_true":
		return "told_user"
	case "certification", "project", "language", "link", "location", "work_authorization":
		return "extras"
	}
	return ""
}

// Normalise lowercases each alphanumeric scalar independently. Runs of all other
// characters become single separators; neither edge gets a space.
func Normalise(text string) string {
	var out strings.Builder
	out.Grow(len(text))
	gap := false
	for _, r := range text {
		if !Alphanumeric(r) {
			gap = true
			continue
		}
		if gap && out.Len() > 0 {
			out.WriteByte(' ')
		}
		gap = false
		switch {
		case r == 'İ':
			out.WriteString("i\u0307") // full, unconditional lowercase mapping
		case r < unicode.MaxASCII:
			out.WriteByte(byte(unicode.ToLower(r)))
		default:
			out.WriteRune(lower(r))
		}
	}
	return out.String()
}

// Alphanumeric matches Rust's char::is_alphanumeric (alphabetic or numeric).
func Alphanumeric(r rune) bool {
	if unicode.IsLetter(r) || unicode.IsNumber(r) || unicode.Is(unicode.Other_Alphabetic, r) {
		return true
	}
	if r < addedAlphabetic[0][0] {
		return false
	}
	i := sort.Search(len(addedAlphabetic), func(i int) bool { return addedAlphabetic[i][1] >= r })
	return i < len(addedAlphabetic) && r >= addedAlphabetic[i][0]
}

// MatchKey identifies a role by organization when one is present (even if empty),
// and other facts by section and text.
func MatchKey(kind, text string, org *string) string {
	if kind == "role" {
		if org != nil {
			text = *org
		}
		return "experience-role|" + Normalise(text)
	}
	return Section(kind) + "|" + Normalise(text)
}

// TombstoneKey remembers the title and dates of a deleted role with a known org.
func TombstoneKey(kind, text string, org *string, title, dates string) string {
	if kind == "role" && org != nil {
		return MatchKey(kind, text, org) + "|" + Normalise(title) + "|" + Normalise(dates)
	}
	return MatchKey(kind, text, nil)
}
