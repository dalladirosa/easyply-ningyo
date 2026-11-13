//! Word lists and the token form used by the "never invent" check.

/// A line's first word may be capitalised without being a name when it is one of these.
#[rustfmt::skip]
pub(super) const LEAD_WORDS: &[&str] = &[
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
];

/// Spelled-out numbers (and any word ending in "fold"); each must appear in the cited facts like a
/// digit run.
#[rustfmt::skip]
pub(super) const NUMBER_WORDS: &[&str] = &[
    "zero", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
    "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
    "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety", "hundred",
    "hundreds", "thousand", "thousands", "million", "millions", "billion", "billions", "dozen",
    "dozens", "half", "halved", "twice", "double", "doubled", "triple", "tripled", "quadruple",
    "quadrupled", "percent",
];

/// English function words and job-post filler, ignored when matching requirements and negative
/// facts, so wording may differ across posts.
#[rustfmt::skip]
pub(super) const STOPWORDS: &[&str] = &[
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
];

/// Lowercase tokens split on anything but letters, digits, `+` and `#`. A leading `+`/`#` is
/// dropped, so `C++`, `C#` and `C` stay distinct while `+30%` is `30`.
pub(super) fn tokens(s: &str) -> Vec<String> {
    s.split(|c: char| !(c.is_alphanumeric() || c == '+' || c == '#'))
        .map(|t| t.trim_start_matches(['+', '#']).to_lowercase())
        .filter(|t| !t.is_empty())
        .collect()
}

pub(super) fn token_form(s: &str) -> String {
    tokens(s).join(" ")
}

pub(super) fn content_words(s: &str) -> Vec<String> {
    tokens(s)
        .into_iter()
        .filter(|t| !STOPWORDS.contains(&t.as_str()))
        .collect()
}

/// True when the shorter text's content words all appear in the longer one's (never for a text
/// with no content words).
pub(super) fn same_ask(a: &str, b: &str) -> bool {
    let (a, b) = (content_words(a), content_words(b));
    let (short, long) = if a.len() <= b.len() { (a, b) } else { (b, a) };
    !short.is_empty() && short.iter().all(|w| long.contains(w))
}
