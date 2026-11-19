//! The CV preview: header from the Contact facts, then the sections, with changed lines marked.

use gpui::{div, prelude::*, px, rgb, rgba, Div, FontWeight};
use career_core::profile::{Fact, FactKind};
use career_core::tailored::{line_changes, LineChange, TailoredCv};

const PAPER: u32 = 0xf4f4f5;
const INK: u32 = 0x18181b;
const SOFT_INK: u32 = 0x52525b;
const REWORDED_TINT: u32 = 0xff9a3c40;
const SUMMARY: &str = "Summary";
const EXPERIENCE: &str = "Experience";

pub(super) struct PreviewLine {
    pub text: String,
    pub change: LineChange,
}

pub(super) struct PreviewSection {
    pub heading: String,
    pub bullets: bool,
    pub lines: Vec<PreviewLine>,
}

pub(super) struct Preview {
    /// The name first, then the other contact details.
    pub header: Vec<String>,
    pub sections: Vec<PreviewSection>,
}

/// The summary comes first as its own section; empty sections are left out.
pub(super) fn preview(cv: &TailoredCv, facts: &[Fact]) -> Preview {
    let changes = line_changes(cv, facts);
    let all = std::iter::once((SUMMARY, &cv.summary))
        .chain(cv.sections.iter().map(|s| (s.heading.as_str(), &s.lines)));
    let sections = all
        .zip(changes)
        .filter(|((_, lines), _)| !lines.is_empty())
        .map(|((heading, lines), changes)| PreviewSection {
            heading: heading.to_string(),
            bullets: heading == EXPERIENCE,
            lines: lines
                .iter()
                .zip(changes)
                .map(|(l, change)| PreviewLine {
                    text: l.text.clone(),
                    change,
                })
                .collect(),
        })
        .collect();
    Preview {
        header: facts
            .iter()
            .filter(|f| f.kind == FactKind::Contact)
            .map(|f| f.text.clone())
            .collect(),
        sections,
    }
}

fn line_row(l: &PreviewLine, bullets: bool) -> Div {
    let text = div()
        .when(l.change == LineChange::Reworded, |d| {
            d.bg(rgba(REWORDED_TINT))
        })
        .child(format!(
            "{}{}",
            if bullets { "\u{2022} " } else { "" },
            l.text
        ));
    let row = div().flex().items_start().gap(px(6.)).child(text);
    if l.change == LineChange::Moved {
        row.child(
            div()
                .flex_none()
                .px(px(5.))
                .rounded_full()
                .border_1()
                .border_color(rgb(SOFT_INK))
                .text_color(rgb(SOFT_INK))
                .text_size(px(9.))
                .child("moved"),
        )
    } else {
        row
    }
}

pub(super) fn document(p: &Preview) -> Div {
    let mut header = div().flex().flex_col().gap(px(2.));
    for (i, line) in p.header.iter().enumerate() {
        header = header.child(if i == 0 {
            div()
                .text_size(px(17.))
                .font_weight(FontWeight::BOLD)
                .child(line.clone())
        } else {
            div()
                .text_size(px(11.))
                .text_color(rgb(SOFT_INK))
                .child(line.clone())
        });
    }
    let mut doc = div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .p(px(18.))
        .rounded(px(10.))
        .bg(rgb(PAPER))
        .text_color(rgb(INK))
        .text_size(px(12.))
        .child(header);
    for s in &p.sections {
        let mut block = div().flex().flex_col().gap(px(3.)).child(
            div()
                .text_size(px(11.))
                .font_weight(FontWeight::BOLD)
                .text_color(rgb(INK))
                .child(s.heading.to_uppercase()),
        );
        for l in &s.lines {
            block = block.child(line_row(l, s.bullets));
        }
        doc = doc.child(block);
    }
    doc
}

#[cfg(test)]
mod tests {
    use super::*;
    use career_core::profile::Source;
    use career_core::tailored::{CvLine, CvSection};

    fn fact(id: i64, kind: FactKind, text: &str) -> Fact {
        Fact {
            id,
            kind,
            text: text.into(),
            source: Source::Cv,
            user_owned: false,
            differs: false,
            answers: None,
        }
    }

    fn line(text: &str, id: i64) -> CvLine {
        CvLine {
            text: text.into(),
            fact_ids: vec![id],
        }
    }

    #[test]
    fn preview_marks_lines_and_reads_the_header_from_contact_facts() {
        let facts = [
            fact(1, FactKind::Contact, "Sample Person"),
            fact(2, FactKind::Contact, "Jakarta"),
            fact(3, FactKind::Skill, "SQL"),
            fact(4, FactKind::Skill, "Python"),
        ];
        let cv = TailoredCv {
            summary: vec![line("Reworded summary", 3)],
            sections: vec![
                CvSection {
                    heading: "Skills".into(),
                    lines: vec![line("Python", 4), line("SQL", 3)],
                },
                CvSection {
                    heading: "Education".into(),
                    lines: vec![],
                },
            ],
        };
        let p = preview(&cv, &facts);
        assert_eq!(p.header, ["Sample Person", "Jakarta"]);
        let heads: Vec<_> = p.sections.iter().map(|s| s.heading.as_str()).collect();
        assert_eq!(heads, ["Summary", "Skills"]);
        assert_eq!(p.sections[0].lines[0].change, LineChange::Reworded);
        // Skills in the profile order are Same; swapped ones are Moved.
        assert_eq!(p.sections[1].lines[0].change, LineChange::Moved);
        assert_eq!(p.sections[1].lines[1].change, LineChange::Moved);
    }
}
