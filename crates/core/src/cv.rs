use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cv {
    pub name: String,
    pub headline: String,
    pub contact: Vec<String>,
    pub sections: Vec<Section>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Section {
    pub title: String,
    pub entries: Vec<Entry>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    pub heading: String,
    pub bullets: Vec<String>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BulletRef {
    pub section: usize,
    pub entry: usize,
    pub bullet: usize,
}

impl Cv {
    pub fn bullet(&self, source: BulletRef) -> Option<&str> {
        self.sections
            .get(source.section)?
            .entries
            .get(source.entry)?
            .bullets
            .get(source.bullet)
            .map(String::as_str)
    }
}

fn heading(line: &str) -> Option<&str> {
    if bullet(line).is_some() {
        return None;
    }
    let title = line.trim_start_matches('#').trim().trim_end_matches(':');
    let known = matches!(
        title.to_lowercase().as_str(),
        "experience"
            | "work experience"
            | "education"
            | "skills"
            | "summary"
            | "projects"
            | "certifications"
            | "languages"
            | "pengalaman"
            | "pengalaman kerja"
            | "pendidikan"
            | "keahlian"
            | "ringkasan"
            | "proyek"
            | "sertifikasi"
            | "bahasa"
    );
    let caps = title.len() <= 60
        && title.chars().any(char::is_alphabetic)
        && title
            .chars()
            .filter(|c| c.is_alphabetic())
            .all(char::is_uppercase);
    (line.starts_with('#') || known || caps).then_some(title)
}

fn bullet(line: &str) -> Option<&str> {
    for prefix in ['-', '*', '•', '–'] {
        if let Some(rest) = line.strip_prefix(prefix) {
            if rest.starts_with(char::is_whitespace) {
                return Some(rest.trim());
            }
        }
    }
    let digits = line.bytes().take_while(u8::is_ascii_digit).count();
    if digits > 0 {
        if let Some(rest) = line[digits..].strip_prefix('.') {
            if rest.starts_with(char::is_whitespace) {
                return Some(rest.trim());
            }
        }
    }
    None
}

pub fn parse_cv_text(text: &str) -> Cv {
    let mut cv = Cv::default();
    let mut named = false;
    let mut continuation = false;
    for raw in text.lines() {
        let line = raw.trim();
        if line.is_empty() {
            continuation = false;
            continue;
        }
        if !named {
            cv.name = line.trim_start_matches('#').trim().into();
            named = true;
            continue;
        }
        if let Some(title) = heading(line) {
            cv.sections.push(Section {
                title: title.into(),
                entries: Vec::new(),
            });
            continuation = false;
        } else if let Some(section) = cv.sections.last_mut() {
            if let Some(text) = bullet(line) {
                if section.entries.is_empty() {
                    section.entries.push(Entry {
                        heading: String::new(),
                        bullets: Vec::new(),
                    });
                }
                section
                    .entries
                    .last_mut()
                    .unwrap()
                    .bullets
                    .push(text.into());
                continuation = true;
            } else if continuation && raw.starts_with(char::is_whitespace) {
                let last = section
                    .entries
                    .last_mut()
                    .unwrap()
                    .bullets
                    .last_mut()
                    .unwrap();
                last.push(' ');
                last.push_str(line);
            } else {
                let plain = matches!(
                    section.title.to_lowercase().as_str(),
                    "skills" | "summary" | "keahlian" | "ringkasan" | "languages" | "bahasa"
                );
                if plain {
                    if section.entries.is_empty() {
                        section.entries.push(Entry {
                            heading: String::new(),
                            bullets: Vec::new(),
                        });
                    }
                    section
                        .entries
                        .last_mut()
                        .unwrap()
                        .bullets
                        .push(line.into());
                } else {
                    section.entries.push(Entry {
                        heading: line.into(),
                        bullets: Vec::new(),
                    });
                }
                continuation = false;
            }
        } else if cv.headline.is_empty() && !line.contains('@') && !line.contains("http") {
            cv.headline = line.into();
        } else {
            cv.contact.push(line.into());
        }
    }
    cv
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn realistic_cv() {
        let cv = parse_cv_text("Alex Doe\nSoftware Engineer\nalex@example.com\n# Summary\nBuilds reliable systems.\nEXPERIENCE\nEngineer, Acme (2020–2024)\n- Built Rust services for 20 clients\n  across two regions.\n- Reduced latency 30%\n\nLead, Beta\n1. Led delivery\nEducation\nUniversity, BSc\nSkills\nRust, SQL, C++\nProjects\nOpen source\n• Maintained tooling");
        assert_eq!(cv.name, "Alex Doe");
        assert_eq!(cv.contact, ["alex@example.com"]);
        assert_eq!(cv.sections.len(), 5);
        assert_eq!(cv.sections[1].entries.len(), 2);
        assert_eq!(
            cv.sections[1].entries[0].bullets[0],
            "Built Rust services for 20 clients across two regions."
        );
        assert_eq!(cv.sections[3].entries[0].heading, "");
        assert_eq!(cv.sections[4].entries[0].bullets, ["Maintained tooling"]);
    }
    #[test]
    fn bahasa_and_empty() {
        assert_eq!(parse_cv_text(" \n"), Cv::default());
        let cv = parse_cv_text("Sari\nPengembang\nRingkasan\nPengembang berpengalaman.\nPengalaman Kerja\nPT Contoh\n– Membangun layanan\n  untuk 10 pelanggan\nPendidikan\nUniversitas Indonesia\nKeahlian\nRust dan SQL");
        assert_eq!(cv.sections.len(), 4);
        assert_eq!(
            cv.sections[1].entries[0].bullets,
            ["Membangun layanan untuk 10 pelanggan"]
        );
        assert_eq!(cv.sections[3].entries[0].heading, "");
    }

    #[test]
    fn uppercase_bullets_are_not_headings_and_blank_lines_end_wrapping() {
        let cv = parse_cv_text("Alex\nSkills\n- AWS\n* C++\n• SQL\n– RUST\n1. HTTP\n\nProjects\nTool\n- Built tools\n  with Rust\n\n  Another project\n- Added tests");
        assert_eq!(cv.sections.len(), 2);
        assert_eq!(
            cv.sections[0].entries[0].bullets,
            ["AWS", "C++", "SQL", "RUST", "HTTP"]
        );
        assert_eq!(cv.sections[1].entries.len(), 2);
        assert_eq!(cv.sections[1].entries[0].bullets, ["Built tools with Rust"]);
    }
}
