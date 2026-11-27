//! Career Memory: the base CV, the career story and the verified building blocks every
//! tailored CV is cut from. UI only for now: demo mode shows the design's fixture, otherwise
//! the page starts empty. Story edits live with the window and are not saved anywhere.

/// Longest story the editor accepts, in chars.
pub const STORY_MAX_CHARS: usize = 4000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BaseCv {
    pub file: String,
    pub roles: u32,
    pub bullets: u32,
}

/// Where a building block was verified: the uploaded CV, the story, or both.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    BaseCv,
    Story,
    Both,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::BaseCv => "Base CV",
            Source::Story => "Story",
            Source::Both => "Base CV + Story",
        }
    }
}

/// One fact a tailored CV may use, under the organisation it happened at.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub org: String,
    pub fact: String,
    pub source: Source,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CareerMemory {
    /// The design's fixture: its story claims "Auto-saved"; a real, unsaved story must not.
    pub demo: bool,
    pub cv: Option<BaseCv>,
    /// Paragraphs separated by `\n`.
    pub story: String,
    pub blocks: Vec<Block>,
}

impl CareerMemory {
    /// The design's fixture in demo mode; empty otherwise.
    pub fn new(demo: bool) -> CareerMemory {
        if demo {
            CareerMemory::demo()
        } else {
            CareerMemory::default()
        }
    }

    fn demo() -> CareerMemory {
        let block = |org: &str, fact: &str, source| Block { org: org.into(), fact: fact.into(), source };
        CareerMemory {
            demo: true,
            cv: Some(BaseCv { file: "CV_Master_2026.pdf".into(), roles: 3, bullets: 11 }),
            story: "I've spent 6 years working between product design and engineering. At Acme Corp, \
                I led the Checkout redesign (+18% conversion, -12% mobile drop-off) working \
                side-by-side with backend engineers, and built a Figma-to-React/SwiftUI design \
                system adopted by 40 engineers.\n\
                Outside my day job, I built WorkCat — a native macOS menu bar utility in SwiftUI \
                that grew organically to 12,000 weekly active users. Before Acme, I spent 3 years \
                at Studio K shipping 0→1 mobile apps and web onboarding flows."
                .into(),
            blocks: vec![
                block("Acme Corp", "Checkout redesign → +18% conversion, -12% mobile drop-off", Source::Both),
                block("Acme Corp", "Cross-platform Figma/React/SwiftUI design system (40 engineers)", Source::BaseCv),
                block("WorkCat", "Native SwiftUI macOS menu bar app → 12,000 weekly active users", Source::Story),
                block("Studio K", "0→1 mobile design language & onboarding across 3 web apps", Source::BaseCv),
            ],
        }
    }
}

/// One story paragraph, and the caret's byte offset in it when the caret sits there.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StoryLine<'a> {
    pub text: &'a str,
    pub caret: Option<usize>,
}

/// Splits `text` into its `\n`-separated paragraphs. `cursor` is a char index into the whole
/// text (`None` while the editor is unfocused); exactly one paragraph gets the caret.
pub fn story_lines(text: &str, cursor: Option<usize>) -> Vec<StoryLine<'_>> {
    let mut start = 0;
    text.split('\n')
        .map(|line| {
            let len = line.chars().count();
            let caret = cursor.filter(|c| (start..=start + len).contains(c)).map(|c| {
                line.char_indices().nth(c - start).map_or(line.len(), |(b, _)| b)
            });
            start += len + 1;
            StoryLine { text: line, caret }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn caret_lands_on_one_paragraph_at_a_byte_offset() {
        // "→" is three bytes: the caret after it must not split it.
        let text = "0→1\nab";
        let carets = |c| story_lines(text, Some(c)).iter().map(|l| l.caret).collect::<Vec<_>>();
        assert_eq!(carets(0), [Some(0), None]);
        assert_eq!(carets(2), [Some(4), None]);
        // The end of the first line and the start of the second are different chars.
        assert_eq!(carets(3), [Some(5), None]);
        assert_eq!(carets(4), [None, Some(0)]);
        assert_eq!(carets(6), [None, Some(2)]);
        assert_eq!(story_lines(text, None).iter().filter(|l| l.caret.is_some()).count(), 0);
    }

    #[test]
    fn empty_lines_stay_as_paragraphs() {
        let lines = story_lines("a\n\nb", Some(2));
        assert_eq!(lines.iter().map(|l| l.text).collect::<Vec<_>>(), ["a", "", "b"]);
        assert_eq!(lines[1].caret, Some(0));
    }
}
