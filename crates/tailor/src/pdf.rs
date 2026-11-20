use ningyo_core::cv::Cv;
use ningyo_core::tailor::{validate, Lang, TailoredCv};
use printpdf::{IndirectFontRef, Mm, PdfDocument, PdfDocumentReference, PdfLayerReference};
use std::fs::OpenOptions;
use std::io::{BufWriter, Cursor, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

const REGULAR: &[u8] = include_bytes!("../../app/assets/fonts/DMSans-Regular.ttf");
const BOLD: &[u8] = include_bytes!("../../app/assets/fonts/DMSans-Bold.ttf");
const WIDTH_MM: f32 = 170.0;

pub fn section_title(title: &str, language: Lang) -> String {
    let pair = match title.to_lowercase().as_str() {
        "experience" | "work experience" | "pengalaman" | "pengalaman kerja" => {
            Some(("Experience", "Pengalaman"))
        }
        "education" | "pendidikan" => Some(("Education", "Pendidikan")),
        "skills" | "keahlian" => Some(("Skills", "Keahlian")),
        "summary" | "ringkasan" => Some(("Summary", "Ringkasan")),
        "projects" | "proyek" => Some(("Projects", "Proyek")),
        "certifications" | "sertifikasi" => Some(("Certifications", "Sertifikasi")),
        "languages" | "bahasa" => Some(("Languages", "Bahasa")),
        _ => None,
    };
    pair.map(|(en, id)| if language == Lang::Id { id } else { en })
        .unwrap_or(title)
        .into()
}

fn text_width(text: &str, size: f32, face: &ttf_parser::Face<'_>) -> f32 {
    text.chars()
        .map(|c| {
            face.glyph_index(c)
                .and_then(|g| face.glyph_hor_advance(g))
                .unwrap_or(0) as f32
        })
        .sum::<f32>()
        / face.units_per_em() as f32
        * size
        * 25.4
        / 72.0
}

fn wrap(text: &str, size: f32, face: &ttf_parser::Face<'_>, width: f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for paragraph in text.lines() {
        for word in paragraph.split_whitespace() {
            if !line.is_empty() && text_width(&format!("{line} {word}"), size, face) > width {
                lines.push(std::mem::take(&mut line));
            }
            if !line.is_empty() {
                line.push(' ');
            }
            for ch in word.chars() {
                if text_width(&format!("{line}{ch}"), size, face) > width && !line.is_empty() {
                    lines.push(std::mem::take(&mut line));
                }
                line.push(ch);
            }
        }
        if !line.is_empty() {
            lines.push(std::mem::take(&mut line));
        }
    }
    lines
}

struct Layout<'a> {
    doc: &'a PdfDocumentReference,
    layer: PdfLayerReference,
    regular: IndirectFontRef,
    bold: IndirectFontRef,
    y: f32,
}

impl Layout<'_> {
    fn text(&mut self, text: &str, size: f32, bold: bool) -> Result<(), String> {
        self.paragraph(text, size, bold, false)
    }

    fn paragraph(&mut self, text: &str, size: f32, bold: bool, bullet: bool) -> Result<(), String> {
        let bytes = if bold { BOLD } else { REGULAR };
        let face = ttf_parser::Face::parse(bytes, 0).map_err(|_| "cannot parse bundled DM Sans")?;
        let indent = if bullet {
            text_width("• ", size, &face)
        } else {
            0.0
        };
        for (index, line) in wrap(text, size, &face, WIDTH_MM - indent)
            .into_iter()
            .enumerate()
        {
            if self.y < 20.0 {
                let (page, layer) = self.doc.add_page(Mm(210.0), Mm(297.0), "CV");
                self.layer = self.doc.get_page(page).get_layer(layer);
                self.y = 277.0;
            }
            if bullet && index == 0 {
                self.layer
                    .use_text("•", size, Mm(20.0), Mm(self.y), &self.regular);
            }
            self.layer.use_text(
                line,
                size,
                Mm(20.0 + indent),
                Mm(self.y),
                if bold { &self.bold } else { &self.regular },
            );
            self.y -= size * 1.45 * 25.4 / 72.0;
        }
        self.y -= 1.0;
        Ok(())
    }
}

pub fn render_pdf(cv: &Cv, tailored: &TailoredCv, path: &Path) -> Result<(), String> {
    let violations = validate(cv, tailored);
    if !violations.is_empty() {
        return Err(format!("cannot render invalid CV: {violations:?}"));
    }
    let (doc, page, layer) = PdfDocument::new(&cv.name, Mm(210.0), Mm(297.0), "CV");
    let regular = doc
        .add_external_font(Cursor::new(REGULAR))
        .map_err(|e| e.to_string())?;
    let bold = doc
        .add_external_font(Cursor::new(BOLD))
        .map_err(|e| e.to_string())?;
    let mut layout = Layout {
        doc: &doc,
        layer: doc.get_page(page).get_layer(layer),
        regular,
        bold,
        y: 277.0,
    };
    layout.text(&cv.name, 20.0, true)?;
    layout.text(&cv.headline, 12.0, false)?;
    for contact in &cv.contact {
        layout.text(contact, 10.0, false)?;
    }
    if let Some(summary) = &tailored.summary {
        layout.text(&summary.text, 11.0, false)?;
    }
    for section in &tailored.sections {
        let original = &cv.sections[section.source];
        layout.y -= 3.0;
        layout.text(
            &section_title(&original.title, tailored.language),
            13.0,
            true,
        )?;
        for entry in &section.entries {
            layout.text(&original.entries[entry.source].heading, 11.0, true)?;
            for bullet in &entry.bullets {
                layout.paragraph(
                    &bullet.text,
                    11.0,
                    false,
                    !original.entries[entry.source].heading.trim().is_empty(),
                )?;
            }
        }
    }
    drop(layout);
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(|e| e.to_string())?
        .as_nanos();
    let tmp = path.with_extension(format!("{}.{}.partial", std::process::id(), stamp));
    let result = (|| {
        let file = OpenOptions::new()
            .write(true)
            .create_new(true)
            .mode(0o600)
            .open(&tmp)
            .map_err(|e| e.to_string())?;
        let mut writer = BufWriter::new(file);
        doc.save(&mut writer).map_err(|e| e.to_string())?;
        writer.flush().map_err(|e| e.to_string())?;
        std::fs::rename(&tmp, path).map_err(|e| e.to_string())
    })();
    if result.is_err() {
        let _ = std::fs::remove_file(&tmp);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn wraps_words_and_long_tokens_to_measured_width() {
        let face = ttf_parser::Face::parse(REGULAR, 0).unwrap();
        let lines = wrap(
            &format!(
                "{}\n{}",
                "Membangun layanan untuk pelanggan. ".repeat(40),
                "x".repeat(1000)
            ),
            11.0,
            &face,
            WIDTH_MM - 4.0,
        );
        assert!(lines.len() > 10);
        assert!(lines
            .iter()
            .all(|line| text_width(line, 11.0, &face) <= WIDTH_MM - 4.0));
        assert_eq!(section_title("Education", Lang::Id), "Pendidikan");
    }
}
