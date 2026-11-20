use ningyo_core::cv::{parse_cv_text, Cv};
use std::path::Path;

pub fn import_cv(path: &Path) -> Result<(Cv, String), String> {
    let extension = path
        .extension()
        .and_then(|s| s.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let text = match extension.as_str() {
        "txt" | "md" => {
            std::fs::read_to_string(path).map_err(|e| format!("cannot read CV: {e}"))?
        }
        "pdf" => {
            pdf_extract::extract_text(path).map_err(|e| format!("cannot extract PDF text: {e}"))?
        }
        "docx" | "rtf" | "doc" => document_text(path)?,
        _ => return Err("supported CV formats: txt, md, pdf, docx, rtf, doc".into()),
    };
    if text.trim().is_empty() {
        return Err("CV has no extractable text (scanned PDFs need OCR)".into());
    }
    let cv = parse_cv_text(&text);
    let source_name = path
        .file_name()
        .ok_or("CV path has no filename")?
        .to_string_lossy()
        .into_owned();
    Ok((cv, source_name))
}

#[cfg(target_os = "macos")]
fn document_text(path: &Path) -> Result<String, String> {
    let path = path
        .canonicalize()
        .map_err(|e| format!("cannot open document: {e}"))?;
    let output = std::process::Command::new("/usr/bin/textutil")
        .args(["-convert", "txt", "-stdout"])
        .arg(path)
        .output()
        .map_err(|e| format!("cannot run textutil: {e}"))?;
    if !output.status.success() {
        return Err("textutil could not convert the document".into());
    }
    String::from_utf8(output.stdout).map_err(|_| "textutil output is not UTF-8".into())
}

#[cfg(not(target_os = "macos"))]
fn document_text(_: &Path) -> Result<String, String> {
    Err("docx/rtf/doc import requires macOS textutil; export to txt, md or PDF instead".into())
}
