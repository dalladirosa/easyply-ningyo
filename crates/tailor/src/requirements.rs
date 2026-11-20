use ningyo_core::tailor::{Lang, Requirements};

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !(c.is_alphanumeric() || matches!(c, '+' | '#' | '.')))
        .map(|s| s.trim_matches('.'))
        .filter(|s| !s.is_empty())
        .map(str::to_lowercase)
        .collect()
}

pub fn offline_requirements(posting: &str) -> Requirements {
    let tokens = words(posting);
    let bahasa = tokens
        .iter()
        .filter(|s| {
            matches!(
                s.as_str(),
                "yang"
                    | "dan"
                    | "dengan"
                    | "untuk"
                    | "kami"
                    | "anda"
                    | "memiliki"
                    | "pengalaman"
                    | "kualifikasi"
                    | "persyaratan"
            )
        })
        .count();
    let language = if bahasa >= 2 { Lang::Id } else { Lang::En };
    let mut items = Vec::new();
    let mut active = false;
    for line in posting
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
    {
        let title = line
            .trim_start_matches('#')
            .trim()
            .trim_end_matches(':')
            .to_lowercase();
        if matches!(
            title.as_str(),
            "requirements"
                | "qualifications"
                | "minimum qualifications"
                | "preferred qualifications"
                | "what you'll bring"
                | "what you bring"
                | "kualifikasi"
                | "persyaratan"
        ) {
            active = true;
            continue;
        }
        if matches!(
            title.as_str(),
            "responsibilities"
                | "benefits"
                | "about us"
                | "what we offer"
                | "tanggung jawab"
                | "tentang kami"
                | "benefit"
        ) || line.starts_with('#')
            || line.ends_with(':')
        {
            active = false;
        }
        if active {
            let text = line.trim_start_matches(['-', '*', '•', '–']).trim();
            let digits = text.bytes().take_while(u8::is_ascii_digit).count();
            let text = if digits > 0 {
                text[digits..]
                    .strip_prefix('.')
                    .map(str::trim)
                    .unwrap_or(text)
            } else {
                text
            };
            if !text.is_empty() && !items.iter().any(|s| s == text) {
                items.push(text.to_owned());
            }
        }
    }
    if items.is_empty() {
        for skill in [
            "Rust",
            "Python",
            "JavaScript",
            "TypeScript",
            "Java",
            "Go",
            "C++",
            "C#",
            "SQL",
            "PostgreSQL",
            "React",
            "Node.js",
            "AWS",
            "Azure",
            "GCP",
            "Docker",
            "Kubernetes",
            "Linux",
            "Git",
            "Excel",
            "Figma",
        ] {
            if tokens.iter().any(|s| s == &skill.to_lowercase()) {
                items.push(skill.into());
            }
        }
    }
    Requirements { language, items }
}
