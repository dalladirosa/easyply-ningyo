package tailor

import (
	"slices"
	"strings"

	"github.com/dalladirosa/easyply-ningyo/server/internal/factkey"
)

// leadWords may start a line capitalised without being names.
var leadWords = []string{
	"a", "achieved", "across", "an", "analysed", "analyzed", "and", "as", "authored", "automated",
	"built", "certified", "collaborated", "communicated", "conducted", "consolidated",
	"contributed", "converted", "coordinated", "created", "cut", "defined", "delivered", "deployed",
	"designed", "detail-oriented", "developed", "documented", "drove", "enabled", "engineered",
	"established", "evaluated", "executed", "expanded", "experienced", "facilitated", "for", "from",
	"generated", "grew", "guided", "helped", "i", "identified", "implemented", "improved", "in",
	"increased", "integrated", "introduced", "investigated", "junior", "launched", "led",
	"maintained", "managed", "measured", "mentored", "migrated", "modeled", "modelled", "monitored",
	"motivated", "my", "negotiated", "on", "optimised", "optimized", "organised", "organized",
	"our", "over", "oversaw", "owned", "partnered", "passionate", "planned", "prepared",
	"presented", "produced", "programmed", "published", "ran", "rebuilt", "redesigned", "reduced",
	"refactored", "researched", "resolved", "responsible", "results-driven", "reviewed", "scaled",
	"senior", "set", "shipped", "simplified", "skilled", "spearheaded", "standardised",
	"standardized", "streamlined", "supported", "taught", "tested", "the", "these", "this", "to",
	"tracked", "trained", "transformed", "translated", "used", "visualised", "visualized", "with",
	"worked", "wrote",
}

// numberWords are spelled-out numbers (as is any word ending in "fold"); each must appear
// in the cited facts like a digit run.
var numberWords = []string{
	"zero", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
	"twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
	"twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety", "hundred",
	"hundreds", "thousand", "thousands", "million", "millions", "billion", "billions", "dozen",
	"dozens", "half", "halved", "twice", "double", "doubled", "triple", "tripled", "quadruple",
	"quadrupled", "percent",
}

// stopwords are English function words and job-post filler, ignored when matching
// requirements and negative facts, so wording may differ across posts.
var stopwords = []string{
	"a", "an", "the", "i", "me", "my", "mine", "we", "us", "our", "ours", "you", "your", "yours",
	"he", "him", "his", "she", "her", "hers", "it", "its", "they", "them", "their", "theirs",
	"this", "that", "these", "those", "who", "whom", "whose", "which", "what", "to", "into", "onto",
	"by", "as", "at", "from", "over", "about", "in", "on", "of", "for", "with", "within", "without",
	"across", "through", "throughout", "during", "before", "after", "above", "below", "under",
	"between", "among", "around", "against", "along", "toward", "towards", "upon", "via", "per",
	"than", "up", "out", "off", "and", "or", "but", "nor", "so", "yet", "if", "because", "while",
	"whether", "either", "neither", "both", "also", "is", "are", "was", "were", "be", "been",
	"being", "am", "will", "would", "can", "could", "should", "must", "may", "might", "shall",
	"have", "has", "had", "having", "do", "does", "did", "not", "no", "all", "any", "each", "every",
	"some", "such", "other", "more", "most", "very", "well", "ability", "able", "closely",
	"including", "ensure", "related", "relevant", "etc", "plus", "e", "g", "ie", "eg", "experience",
	"using", "knowledge", "skill", "skills", "proficiency", "proficient", "familiarity", "familiar",
	"strong", "good", "solid", "years", "year", "production", "environment", "tools", "tool",
	"working", "hands",
}

// tokens are lowercase runs of letters, digits, `+` and `#`. A leading `+`/`#` is dropped,
// so `C++`, `C#` and `C` stay distinct while `+30%` is `30`.
func tokens(s string) []string {
	var out []string
	for _, t := range strings.FieldsFunc(s, func(r rune) bool { return !(factkey.Alphanumeric(r) || r == '+' || r == '#') }) {
		if t = strings.ToLower(strings.TrimLeft(t, "+#")); t != "" {
			out = append(out, t)
		}
	}
	return out
}

func tokenForm(s string) string { return strings.Join(tokens(s), " ") }

func contentWords(s string) []string {
	var out []string
	for _, t := range tokens(s) {
		if !slices.Contains(stopwords, t) {
			out = append(out, t)
		}
	}
	return out
}

// sameAsk is true when the shorter text's content words all appear in the longer one's
// (never for a text with no content words).
func sameAsk(a, b string) bool {
	short, long := contentWords(a), contentWords(b)
	if len(short) > len(long) {
		short, long = long, short
	}
	if len(short) == 0 {
		return false
	}
	for _, w := range short {
		if !slices.Contains(long, w) {
			return false
		}
	}
	return true
}
