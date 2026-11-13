use crate::model::{Question, Stage, Status};

const ALL_STAGES: [Stage; 9] = [
    Stage::Found,
    Stage::Matched,
    Stage::Tailoring,
    Stage::Ready,
    Stage::Submitted,
    Stage::Waiting,
    Stage::Interview,
    Stage::Rejected,
    Stage::Skipped,
];

// Tagged string, not serde: `stage:<label>` or `needs:<resume label>|<key>|<prompt>`
// where `\` and `|` inside key/prompt are backslash-escaped.
pub(super) fn encode_status(status: &Status) -> String {
    let esc = |s: &str| s.replace('\\', "\\\\").replace('|', "\\|");
    match status {
        Status::InStage(s) => format!("stage:{}", s.label()),
        Status::NeedsYou {
            resume_at,
            question,
        } => {
            format!(
                "needs:{}|{}|{}",
                resume_at.label(),
                esc(&question.key),
                esc(&question.prompt)
            )
        }
    }
}

pub(super) fn stage_from_label(label: &str) -> Result<Stage, String> {
    ALL_STAGES
        .into_iter()
        .find(|s| s.label() == label)
        .ok_or_else(|| format!("unknown stage label {label:?}"))
}

pub(super) fn split_unescaped(s: &str) -> Result<Vec<String>, String> {
    let (mut parts, mut cur) = (Vec::new(), String::new());
    let mut chars = s.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => cur.push(chars.next().ok_or("dangling escape in status")?),
            '|' => parts.push(std::mem::take(&mut cur)),
            c => cur.push(c),
        }
    }
    parts.push(cur);
    Ok(parts)
}

pub(super) fn decode_status(s: &str) -> Result<Status, String> {
    if let Some(label) = s.strip_prefix("stage:") {
        return stage_from_label(label).map(Status::InStage);
    }
    let rest = s
        .strip_prefix("needs:")
        .ok_or_else(|| format!("unknown status {s:?}"))?;
    match <[String; 3]>::try_from(split_unescaped(rest)?) {
        Ok([label, key, prompt]) => Ok(Status::NeedsYou {
            resume_at: stage_from_label(&label)?,
            question: Question { key, prompt },
        }),
        Err(_) => Err(format!("malformed needs status {s:?}")),
    }
}
