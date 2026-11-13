use super::*;
use ningyo_core::profile::{FactKind, Source};
use ningyo_core::tailored::{CvLine, CvSection};

fn contact(id: i64, text: &str) -> Fact {
    Fact {
        id,
        kind: FactKind::Contact,
        text: text.into(),
        source: Source::Cv,
        user_owned: false,
        differs: false,
    }
}

fn line(text: &str) -> CvLine {
    CvLine {
        text: text.into(),
        fact_ids: vec![1],
    }
}

fn section(heading: &str, lines: &[&str]) -> CvSection {
    CvSection {
        heading: heading.into(),
        lines: lines.iter().map(|t| line(t)).collect(),
    }
}

fn header() -> Vec<Fact> {
    vec![contact(1, "Sari Wulandari"), contact(2, "sari@example.sg")]
}

fn sample() -> TailoredCv {
    TailoredCv {
        summary: vec![line("Data analyst who builds dashboards")],
        sections: vec![
            section(
                "Experience",
                &["Analyst at Acme, 2021-2024", "Built weekly reports"],
            ),
            section("Skills", &["SQL", "Looker"]),
            section("Education", &["BSc Statistics, Universitas Gadjah Mada"]),
        ],
    }
}

fn text_of(bytes: &[u8]) -> String {
    pdf_extract::extract_text_from_mem(bytes).expect("extract")
}

fn pos(text: &str, needle: &str) -> usize {
    text.find(needle)
        .unwrap_or_else(|| panic!("missing {needle}"))
}

#[test]
fn pdf_text_is_extractable_in_order() {
    let text = text_of(&render_cv(&sample(), &header()).expect("render"));
    let order = [
        "Summary",
        "Data analyst who builds dashboards",
        "Experience",
        "Analyst at Acme, 2021-2024",
        "Built weekly reports",
        "Skills",
        "Looker",
        "Education",
        "BSc Statistics, Universitas Gadjah Mada",
    ];
    let at: Vec<usize> = order.iter().map(|n| pos(&text, n)).collect();
    assert!(at.windows(2).all(|w| w[0] < w[1]), "{at:?}");
}

#[test]
fn contact_header_comes_first() {
    let text = text_of(&render_cv(&sample(), &header()).expect("render"));
    assert!(pos(&text, "Sari Wulandari") < pos(&text, "sari@example.sg"));
    assert!(pos(&text, "sari@example.sg") < pos(&text, "Summary"));
}

#[test]
fn empty_summary_has_no_summary_heading() {
    let cv = TailoredCv {
        summary: vec![],
        ..sample()
    };
    assert!(!text_of(&render_cv(&cv, &header()).expect("render")).contains("Summary"));
}

#[test]
fn long_url_and_many_bullets_wrap_and_paginate() {
    let url = format!("https://example.sg/{}", "path/segment-".repeat(15));
    assert!(url.len() >= 200);
    let bullets: Vec<String> = (0..40)
        .map(|i| {
            format!(
                "Delivered report number {i}: {}",
                "weekly sales figures and churn ".repeat(3)
            )
        })
        .collect();
    let mut lines: Vec<&str> = bullets.iter().map(String::as_str).collect();
    lines.insert(3, &url);
    let cv = TailoredCv {
        summary: vec![],
        sections: vec![section("Experience", &lines)],
    };
    let bytes = render_cv(&cv, &header()).expect("render");
    let pages = pdf_extract::Document::load_mem(&bytes)
        .expect("load")
        .get_pages()
        .len();
    assert!(pages >= 2, "pages {pages}");
    let text = text_of(&bytes);
    assert!(text.replace(['\n', ' '], "").contains(&url));
    assert!(text.contains("Delivered report number 39"));
    assert!(
        text.lines().all(|l| l.chars().count() <= 130),
        "line too long"
    );
}

#[test]
fn indonesian_diacritics_survive() {
    let cv = TailoredCv {
        summary: vec![line("Café Jalan Cikapundung")],
        sections: vec![],
    };
    let text = text_of(&render_cv(&cv, &header()).expect("render"));
    assert!(text.contains("Café Jalan Cikapundung"), "{text}");
}

#[test]
fn bullet_is_not_stranded_before_a_long_url() {
    let url = format!("https://example.sg/{}", "x".repeat(150));
    let cv = TailoredCv {
        summary: vec![],
        sections: vec![section("Skills", &[&url])],
    };
    let text = text_of(&render_cv(&cv, &header()).expect("render"));
    assert!(text.lines().all(|l| l.trim() != "\u{2022}"), "{text}");
}
