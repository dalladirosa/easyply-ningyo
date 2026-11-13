//! Renders a tailored CV as a single-column, text-only A4 PDF.

use layout::Measure;
use ningyo_core::profile::Fact;
use ningyo_core::tailored::TailoredCv;
use printpdf::{IndirectFontRef, Mm, PdfDocument, PdfLayerReference};

mod layout;

const REGULAR: &[u8] = include_bytes!("../../app/assets/fonts/DMSans-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../../app/assets/fonts/DMSans-Bold.ttf");

const PAGE_W_MM: f32 = 210.0;
const PAGE_H_MM: f32 = 297.0;
const MARGIN_MM: f32 = 20.0;
const PT_PER_MM: f32 = 72.0 / 25.4;
const LINE_HEIGHT: f32 = 1.3;
const NAME_PT: f32 = 18.0;
const CONTACT_PT: f32 = 9.5;
const HEADING_PT: f32 = 11.0;
const BODY_PT: f32 = 10.0;
const SECTION_GAP_PT: f32 = 8.0;
const EXPERIENCE: &str = "Experience";
const BULLET: &str = "\u{2022} ";

#[derive(Debug, PartialEq, Eq)]
pub enum PdfError {
    Font,
    /// Some text has characters the CV font has no glyph for.
    UnsupportedCharacters,
    Write,
}

struct Fonts<'a> {
    regular: &'a IndirectFontRef,
    bold: &'a IndirectFontRef,
}

/// Mutable drawing cursor; the only state, kept private to rendering.
struct Page {
    doc: printpdf::PdfDocumentReference,
    layer: PdfLayerReference,
    y_pt: f32,
}

impl Page {
    fn new_page(&mut self) {
        let (page, layer) = self.doc.add_page(Mm(PAGE_W_MM), Mm(PAGE_H_MM), "Layer");
        self.layer = self.doc.get_page(page).get_layer(layer);
        self.y_pt = top_pt();
    }

    fn line(&mut self, text: &str, size: f32, font: &IndirectFontRef) {
        let step = size * LINE_HEIGHT;
        if self.y_pt - step < MARGIN_MM * PT_PER_MM {
            self.new_page();
        }
        self.y_pt -= step;
        let y_mm = self.y_pt / PT_PER_MM;
        self.layer
            .use_text(text, size, Mm(MARGIN_MM), Mm(y_mm), font);
    }

    fn gap(&mut self, pt: f32) {
        self.y_pt -= pt;
    }
}

fn top_pt() -> f32 {
    (PAGE_H_MM - MARGIN_MM) * PT_PER_MM
}

fn width_pt() -> f32 {
    (PAGE_W_MM - 2.0 * MARGIN_MM) * PT_PER_MM
}

pub fn render_cv(cv: &TailoredCv, contact: &[Fact]) -> Result<Vec<u8>, PdfError> {
    let regular_m = Measure::new(REGULAR).ok_or(PdfError::Font)?;
    let bold_m = Measure::new(BOLD).ok_or(PdfError::Font)?;
    let (doc, page, layer) = PdfDocument::new("CV", Mm(PAGE_W_MM), Mm(PAGE_H_MM), "Layer");
    let regular = doc.add_external_font(REGULAR).map_err(|_| PdfError::Font)?;
    let bold = doc.add_external_font(BOLD).map_err(|_| PdfError::Font)?;
    let fonts = Fonts {
        regular: &regular,
        bold: &bold,
    };
    let layer = doc.get_page(page).get_layer(layer);
    let mut out = Page {
        doc,
        layer,
        y_pt: top_pt(),
    };

    if !drawable(cv, contact, (&regular_m, &bold_m)) {
        return Err(PdfError::UnsupportedCharacters);
    }
    if let Some((name, rest)) = contact.split_first() {
        for l in bold_m.wrap(&name.text, NAME_PT, width_pt()) {
            out.line(&l, NAME_PT, fonts.bold);
        }
        if !rest.is_empty() {
            let others: Vec<&str> = rest.iter().map(|f| f.text.as_str()).collect();
            for l in regular_m.wrap(&others.join(" | "), CONTACT_PT, width_pt()) {
                out.line(&l, CONTACT_PT, fonts.regular);
            }
        }
    }
    if !cv.summary.is_empty() {
        let lines: Vec<&str> = cv.summary.iter().map(|l| l.text.as_str()).collect();
        section(
            &mut out,
            &fonts,
            (&regular_m, &bold_m),
            "Summary",
            &lines,
            false,
        );
    }
    for s in &cv.sections {
        let lines: Vec<&str> = s.lines.iter().map(|l| l.text.as_str()).collect();
        section(
            &mut out,
            &fonts,
            (&regular_m, &bold_m),
            &s.heading,
            &lines,
            s.heading == EXPERIENCE,
        );
    }
    out.doc.save_to_bytes().map_err(|_| PdfError::Write)
}

/// Every character is checked against the face that will draw it (names and headings: Bold).
fn drawable(cv: &TailoredCv, contact: &[Fact], (regular, bold): (&Measure, &Measure)) -> bool {
    let name_ok = contact.first().is_none_or(|n| bold.covers(&n.text));
    let rest_ok = contact.iter().skip(1).all(|f| regular.covers(&f.text));
    let summary_ok = cv.summary.iter().all(|l| regular.covers(&l.text)) && bold.covers("Summary");
    let sections_ok = cv
        .sections
        .iter()
        .all(|s| bold.covers(&s.heading) && s.lines.iter().all(|l| regular.covers(&l.text)));
    name_ok && rest_ok && summary_ok && sections_ok && regular.covers(BULLET)
}

fn section(
    out: &mut Page,
    fonts: &Fonts,
    (regular_m, bold_m): (&Measure, &Measure),
    heading: &str,
    lines: &[&str],
    bullets: bool,
) {
    out.gap(SECTION_GAP_PT);
    for l in bold_m.wrap(heading, HEADING_PT, width_pt()) {
        out.line(&l, HEADING_PT, fonts.bold);
    }
    let prefix = if bullets { BULLET } else { "" };
    for text in lines {
        let marked = format!("{prefix}{text}");
        for l in regular_m.wrap(&marked, BODY_PT, width_pt()) {
            out.line(&l, BODY_PT, fonts.regular);
        }
    }
}

#[cfg(test)]
mod tests;
