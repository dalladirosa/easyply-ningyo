//! Word lists and the token form used by the "never invent" check.

/// A line's first word may be capitalised without being a name when it is one of these.
#[rustfmt::skip]
pub(super) const LEAD_WORDS: &[&str] = &[
    "a", "achieved", "across", "an", "analysed", "analyzed", "and", "as", "automated", "built",
    "collaborated", "conducted", "consolidated", "contributed", "converted", "coordinated",
    "created", "cut", "defined", "delivered", "deployed", "designed", "developed", "documented",
    "drove", "enabled", "engineered", "established", "evaluated", "executed", "expanded",
    "facilitated", "for", "from", "grew", "guided", "helped", "i", "identified", "implemented",
    "improved", "in", "increased", "integrated", "introduced", "investigated", "launched", "led",
    "maintained", "managed", "measured", "mentored", "migrated", "modeled", "modelled", "monitored",
    "my", "negotiated", "on", "optimised", "optimized", "organised", "organized", "our", "over",
    "oversaw", "owned", "partnered", "planned", "prepared", "presented", "produced", "programmed",
    "published", "ran", "rebuilt", "redesigned", "reduced", "refactored", "researched", "resolved",
    "responsible", "reviewed", "scaled", "set", "shipped", "simplified", "spearheaded",
    "standardised", "standardized", "streamlined", "supported", "taught", "tested", "the", "these",
    "this", "to", "tracked", "trained", "transformed", "translated", "used", "visualised",
    "visualized", "with", "worked", "wrote",
];

/// Spelled-out numbers; each must appear in the cited facts like a digit run.
#[rustfmt::skip]
pub(super) const NUMBER_WORDS: &[&str] = &[
    "zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten", "eleven",
    "twelve", "thirteen", "fourteen", "fifteen", "sixteen", "seventeen", "eighteen", "nineteen",
    "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety", "hundred",
    "thousand", "million", "billion", "dozen", "half", "twice", "double", "doubled", "triple",
    "tripled", "quadruple", "quadrupled", "percent",
];

/// Ignored when matching requirements and negative facts, so wording differs across posts.
#[rustfmt::skip]
pub(super) const STOPWORDS: &[&str] = &[
    "experience", "with", "in", "of", "and", "or", "the", "a", "an", "for", "using", "knowledge",
    "skill", "skills", "proficiency", "proficient", "familiarity", "familiar", "strong", "good",
    "solid", "years", "year", "production", "environment", "tools", "tool", "working", "hands",
    "on", "plus", "etc",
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
