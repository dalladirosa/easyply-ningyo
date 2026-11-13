//! Tailoring records (one per job post) and gap answers. Separate from `applications`.

use crate::profile::{Fact, FactKind, NewFact, Source};
use crate::tailored::{check_cv, RemovedLine, RemovedReason, Requirement, TailoredCv};
use crate::{Store, StoreError};
use rusqlite::{params, OptionalExtension, Row};
use serde::{de::DeserializeOwned, Serialize};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Tailoring {
    pub id: i64,
    pub created_at: i64,
    pub company: String,
    pub role: String,
    pub post: String,
    pub requirements: Vec<Requirement>,
    pub cv: Option<TailoredCv>,
    pub removed: Vec<RemovedLine>,
    pub skipped: Vec<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GapAnswer {
    Yes(String),
    No,
    Skip,
}

const COLUMNS: &str =
    "id, created_at, company, role, post, requirements_json, cv_json, removed_json, skipped_json";

fn to_json<T: Serialize>(value: &T) -> Result<String, StoreError> {
    serde_json::to_string(value).map_err(|e| StoreError::Sql(format!("cannot encode: {e}")))
}

fn from_json<T: DeserializeOwned>(row: &Row, col: usize) -> rusqlite::Result<T> {
    let raw: String = row.get(col)?;
    serde_json::from_str(&raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(col, rusqlite::types::Type::Text, e.into())
    })
}

fn read_tailoring(row: &Row) -> rusqlite::Result<Tailoring> {
    Ok(Tailoring {
        id: row.get(0)?,
        created_at: row.get(1)?,
        company: row.get(2)?,
        role: row.get(3)?,
        post: row.get(4)?,
        requirements: from_json(row, 5)?,
        cv: from_json(row, 6)?,
        removed: from_json(row, 7)?,
        skipped: from_json(row, 8)?,
    })
}

impl Store {
    pub fn insert_tailoring(
        &self,
        company: &str,
        role: &str,
        post: &str,
        requirements: &[Requirement],
        now: i64,
    ) -> Result<Tailoring, StoreError> {
        self.conn.execute(
            "INSERT INTO tailorings
             (created_at, company, role, post, requirements_json, cv_json, removed_json, skipped_json)
             VALUES (?1, ?2, ?3, ?4, ?5, 'null', '[]', '[]')",
            params![now, company, role, post, to_json(&requirements)?],
        )?;
        self.tailoring(self.conn.last_insert_rowid())
    }

    /// Newest first; ties by id, newest first.
    pub fn tailorings(&self) -> Result<Vec<Tailoring>, StoreError> {
        let sql = format!("SELECT {COLUMNS} FROM tailorings ORDER BY created_at DESC, id DESC");
        let mut stmt = self.conn.prepare(&sql)?;
        let all = stmt
            .query_map([], read_tailoring)?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(all)
    }

    pub fn tailoring(&self, id: i64) -> Result<Tailoring, StoreError> {
        let sql = format!("SELECT {COLUMNS} FROM tailorings WHERE id = ?1");
        self.conn
            .query_row(&sql, [id], read_tailoring)
            .optional()?
            .ok_or(StoreError::NotFound(id))
    }

    /// Saves every field but `id` and `created_at`.
    pub fn update_tailoring(&self, t: &Tailoring) -> Result<(), StoreError> {
        let changed = self.conn.execute(
            "UPDATE tailorings SET company = ?1, role = ?2, post = ?3, requirements_json = ?4,
             cv_json = ?5, removed_json = ?6, skipped_json = ?7 WHERE id = ?8",
            params![
                t.company,
                t.role,
                t.post,
                to_json(&t.requirements)?,
                to_json(&t.cv)?,
                to_json(&t.removed)?,
                to_json(&t.skipped)?,
                t.id
            ],
        )?;
        match changed {
            0 => Err(StoreError::NotFound(t.id)),
            _ => Ok(()),
        }
    }

    pub fn delete_tailoring(&self, id: i64) -> Result<(), StoreError> {
        match self
            .conn
            .execute("DELETE FROM tailorings WHERE id = ?1", [id])?
        {
            0 => Err(StoreError::NotFound(id)),
            _ => Ok(()),
        }
    }
}

/// A saved CV checked again against the profile as it is now: the lines it still backs, and the
/// saved removed lines plus any newly failing ones (as `Outdated`). `None` when there is no CV.
pub fn recheck(t: &Tailoring, facts: &[Fact]) -> Option<(TailoredCv, Vec<RemovedLine>)> {
    let cv = t.cv.as_ref()?;
    let (kept, now) = check_cv(cv, facts, &t.requirements);
    let outdated = now.into_iter().map(|r| RemovedLine {
        reason: RemovedReason::Outdated,
        ..r
    });
    Some((kept, t.removed.iter().cloned().chain(outdated).collect()))
}

/// `Yes` saves the detail (the user's own words) as a `Told` fact that `answers` the requirement
/// (a blank detail saves nothing; the same answer to the same requirement is returned, not added
/// again); `No` saves the requirement as a `NotTrue` fact; `Skip` records it as skipped on this
/// tailoring only.
pub fn answer_gap(
    store: &Store,
    tailoring: i64,
    requirement: &str,
    answer: &GapAnswer,
) -> Result<Option<Fact>, StoreError> {
    let told = |kind: FactKind, text: &str| {
        let fact = NewFact {
            kind,
            text: text.to_string(),
            source: Source::User,
        };
        store.insert_fact(&fact, true).map(Some)
    };
    match answer {
        GapAnswer::Yes(detail) if detail.trim().is_empty() => Ok(None),
        GapAnswer::Yes(detail) => {
            let (text, req) = (detail.trim(), requirement.trim());
            // The same answer twice (for example after a failed re-run) is one fact.
            let existing = store.facts()?.into_iter().find(|f| {
                f.kind == FactKind::Told && f.text == text && f.answers.as_deref() == Some(req)
            });
            match existing {
                Some(f) => Ok(Some(f)),
                None => store.insert_told(text, req).map(Some),
            }
        }
        GapAnswer::No => told(FactKind::NotTrue, requirement),
        GapAnswer::Skip => {
            let t = store.tailoring(tailoring)?;
            let skipped = t
                .skipped
                .iter()
                .cloned()
                .chain(std::iter::once(requirement.to_string()))
                .collect();
            store.update_tailoring(&Tailoring { skipped, ..t })?;
            Ok(None)
        }
    }
}

#[cfg(test)]
mod tests;
