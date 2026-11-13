use crate::profile::{
    match_key, normalise, tombstone_key, Fact, FactId, FactKind, NewFact, Source,
};
use crate::{Store, StoreError};
use rusqlite::{params, OptionalExtension, Row};

const COLUMNS: &str =
    "id, kind, org, title, dates, parent, text, source, user_owned, differs, answers";

fn kind_label(kind: &FactKind) -> &'static str {
    match kind {
        FactKind::Contact => "contact",
        FactKind::Summary => "summary",
        FactKind::Role { .. } => "role",
        FactKind::Bullet { .. } => "bullet",
        FactKind::Skill => "skill",
        FactKind::Education => "education",
        FactKind::Told => "told",
        FactKind::NotTrue => "not_true",
    }
}

fn source_label(s: Source) -> &'static str {
    match s {
        Source::Cv => "cv",
        Source::LinkedIn => "linkedin",
        Source::User => "user",
    }
}

fn bad_value(col: usize, what: &str, v: &str) -> rusqlite::Error {
    rusqlite::Error::FromSqlConversionFailure(
        col,
        rusqlite::types::Type::Text,
        format!("unknown {what} {v:?}").into(),
    )
}

fn read_fact(row: &Row) -> rusqlite::Result<Fact> {
    let kind_s: String = row.get(1)?;
    let kind = match kind_s.as_str() {
        "contact" => FactKind::Contact,
        "summary" => FactKind::Summary,
        "role" => FactKind::Role {
            org: row.get(2)?,
            title: row.get(3)?,
            dates: row.get(4)?,
        },
        "bullet" => FactKind::Bullet { role: row.get(5)? },
        "skill" => FactKind::Skill,
        "education" => FactKind::Education,
        "told" => FactKind::Told,
        "not_true" => FactKind::NotTrue,
        other => return Err(bad_value(1, "fact kind", other)),
    };
    let source_s: String = row.get(7)?;
    let source = match source_s.as_str() {
        "cv" => Source::Cv,
        "linkedin" => Source::LinkedIn,
        "user" => Source::User,
        other => return Err(bad_value(7, "fact source", other)),
    };
    Ok(Fact {
        id: row.get(0)?,
        kind,
        text: row.get(6)?,
        source,
        user_owned: row.get::<_, i64>(8)? != 0,
        differs: row.get::<_, i64>(9)? != 0,
        answers: row.get(10)?,
    })
}

impl Store {
    fn fact(&self, id: FactId) -> Result<Fact, StoreError> {
        let sql = format!("SELECT {COLUMNS} FROM facts WHERE id = ?1");
        self.conn
            .query_row(&sql, [id], read_fact)
            .optional()?
            .ok_or(StoreError::NotFound(id))
    }

    /// Ordered by section, then id.
    pub fn facts(&self) -> Result<Vec<Fact>, StoreError> {
        let sql = format!("SELECT {COLUMNS} FROM facts ORDER BY id");
        let mut stmt = self.conn.prepare(&sql)?;
        let mut all = stmt
            .query_map([], read_fact)?
            .collect::<Result<Vec<_>, _>>()?;
        all.sort_by_key(|f| (f.kind.section(), f.id));
        Ok(all)
    }

    pub fn insert_fact(&self, f: &NewFact, user_owned: bool) -> Result<Fact, StoreError> {
        let (org, title, dates, parent) = match &f.kind {
            FactKind::Role { org, title, dates } => (
                Some(org.as_str()),
                Some(title.as_str()),
                Some(dates.as_str()),
                None,
            ),
            FactKind::Bullet { role } => {
                let is_role = self.conn.query_row(
                    "SELECT COUNT(*) FROM facts WHERE id = ?1 AND kind = 'role'",
                    [role],
                    |r| r.get::<_, i64>(0),
                )?;
                if is_role == 0 {
                    return Err(StoreError::NotFound(*role));
                }
                (None, None, None, Some(*role))
            }
            _ => (None, None, None, None),
        };
        self.conn.execute(
            "INSERT INTO facts (kind, org, title, dates, parent, text, source, user_owned)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
            params![
                kind_label(&f.kind),
                org,
                title,
                dates,
                parent,
                f.text,
                source_label(f.source),
                user_owned
            ],
        )?;
        self.fact(self.conn.last_insert_rowid())
    }

    /// A user-owned `Told` fact whose citable text is `detail` only; `requirement` is kept apart.
    pub fn insert_told(&self, detail: &str, requirement: &str) -> Result<Fact, StoreError> {
        self.conn.execute(
            "INSERT INTO facts (kind, text, source, user_owned, answers)
             VALUES ('told', ?1, 'user', 1, ?2)",
            params![detail, requirement],
        )?;
        self.fact(self.conn.last_insert_rowid())
    }

    /// Marks the fact user-owned. A non-role fact's old `match_key` is tombstoned, so re-importing
    /// the original text does not add it again (a role matches by org and needs no tombstone).
    pub fn update_fact_text(&self, id: FactId, text: &str) -> Result<Fact, StoreError> {
        let old = self.fact(id)?;
        let tx = self.conn.unchecked_transaction()?;
        if !matches!(old.kind, FactKind::Role { .. }) {
            tx.execute(
                "INSERT OR IGNORE INTO tombstones (key) VALUES (?1)",
                [match_key(&old.kind, &old.text)],
            )?;
        }
        tx.execute(
            "UPDATE facts SET text = ?1, user_owned = 1 WHERE id = ?2",
            params![text, id],
        )?;
        tx.commit()?;
        self.fact(id)
    }

    /// Corrects a role's parts. Marks it user-owned and rebuilds `text` as "title, org, dates"
    /// (no trailing ", dates" when dates is empty). Any other fact is `NotFound`.
    pub fn update_role(
        &self,
        id: FactId,
        org: &str,
        title: &str,
        dates: &str,
    ) -> Result<Fact, StoreError> {
        let old = self.fact(id)?;
        if !matches!(old.kind, FactKind::Role { .. }) {
            return Err(StoreError::NotFound(id));
        }
        let (org, title, dates) = (org.trim(), title.trim(), dates.trim());
        if org.is_empty() || title.is_empty() {
            return Err(StoreError::Sql(
                "role needs an organisation and a title".into(),
            ));
        }
        let text = if dates.is_empty() {
            format!("{title}, {org}")
        } else {
            format!("{title}, {org}, {dates}")
        };
        // The pre-edit key is remembered too, so deleting the edited role keeps the CV's role away.
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO tombstones (key) VALUES (?1)",
            [tombstone_key(&old.kind, &old.text)],
        )?;
        tx.execute(
            "UPDATE facts SET org = ?1, title = ?2, dates = ?3, text = ?4, user_owned = 1 WHERE id = ?5",
            params![org, title, dates, text, id],
        )?;
        tx.commit()?;
        self.fact(id)
    }

    /// Remembers the fact's `tombstone_key` so a re-import does not bring it back; a role takes
    /// its bullets with it. Deleting one of a differing pair of roles clears the flag on the other.
    pub fn delete_fact(&self, id: FactId) -> Result<(), StoreError> {
        let fact = self.fact(id)?;
        let partner = self.lone_differs_partner(&fact)?;
        let tx = self.conn.unchecked_transaction()?;
        tx.execute(
            "INSERT OR IGNORE INTO tombstones (key) VALUES (?1)",
            [tombstone_key(&fact.kind, &fact.text)],
        )?;
        tx.execute("DELETE FROM facts WHERE parent = ?1", [id])?;
        tx.execute("DELETE FROM facts WHERE id = ?1", [id])?;
        if let Some(other) = partner {
            tx.execute("UPDATE facts SET differs = 0 WHERE id = ?1", [other])?;
        }
        Ok(tx.commit()?)
    }

    /// The only other differing role at a differing role's org, if there is exactly one.
    fn lone_differs_partner(&self, fact: &Fact) -> Result<Option<FactId>, StoreError> {
        let FactKind::Role { org, .. } = &fact.kind else {
            return Ok(None);
        };
        if !fact.differs {
            return Ok(None);
        }
        let others: Vec<FactId> = self
            .facts()?
            .into_iter()
            .filter(|f| f.id != fact.id && f.differs)
            .filter(|f| matches!(&f.kind, FactKind::Role { org: o, .. } if normalise(o) == normalise(org)))
            .map(|f| f.id)
            .collect();
        Ok(match others.as_slice() {
            [one] => Some(*one),
            _ => None,
        })
    }

    pub fn tombstones(&self) -> Result<Vec<String>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT key FROM tombstones ORDER BY key")?;
        let keys = stmt
            .query_map([], |r| r.get(0))?
            .collect::<Result<Vec<String>, _>>()?;
        Ok(keys)
    }

    pub fn set_differs(&self, id: FactId, differs: bool) -> Result<(), StoreError> {
        match self.conn.execute(
            "UPDATE facts SET differs = ?1 WHERE id = ?2",
            params![differs, id],
        )? {
            0 => Err(StoreError::NotFound(id)),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use crate::profile::*;
    use crate::{Store, StoreError};

    fn nf(kind: FactKind, text: &str) -> NewFact {
        NewFact {
            kind,
            text: text.into(),
            source: Source::Cv,
        }
    }

    fn role_kind() -> FactKind {
        FactKind::Role {
            org: "Kopi Studio".into(),
            title: "Data Analyst".into(),
            dates: "2021 to 2024".into(),
        }
    }

    #[test]
    fn facts_round_trip_all_kinds() {
        let s = Store::open_in_memory().unwrap();
        let role = s
            .insert_fact(
                &nf(role_kind(), "Data Analyst, Kopi Studio, 2021 to 2024"),
                false,
            )
            .unwrap();
        let kinds = [
            FactKind::Contact,
            FactKind::Summary,
            FactKind::Bullet { role: role.id },
            FactKind::Skill,
            FactKind::Education,
            FactKind::Told,
            FactKind::NotTrue,
        ];
        for k in kinds.iter() {
            s.insert_fact(&nf(k.clone(), "x"), false).unwrap();
        }
        let all = s.facts().unwrap();
        assert_eq!(all.len(), 8);
        assert_eq!(all[0].kind, FactKind::Contact);
        assert!(all.iter().any(|f| f.kind == role_kind()));
        assert!(all
            .iter()
            .any(|f| f.kind == FactKind::Bullet { role: role.id }));
        assert_eq!(all.last().unwrap().kind, FactKind::NotTrue);
    }

    #[test]
    fn edit_marks_user_owned() {
        let s = Store::open_in_memory().unwrap();
        let f = s.insert_fact(&nf(FactKind::Skill, "SQL"), false).unwrap();
        assert!(!f.user_owned);
        let e = s.update_fact_text(f.id, "SQL and dbt").unwrap();
        assert!(e.user_owned);
        assert_eq!(e.text, "SQL and dbt");
        s.set_differs(f.id, true).unwrap();
        assert!(s.facts().unwrap()[0].differs);
    }

    #[test]
    fn update_role_rebuilds_text_and_marks_user_owned() {
        let s = Store::open_in_memory().unwrap();
        let role = s.insert_fact(&nf(role_kind(), "r"), false).unwrap();
        let e = s
            .update_role(role.id, "Kopi Co", "Analyst", "2022")
            .unwrap();
        assert!(e.user_owned);
        assert_eq!(e.text, "Analyst, Kopi Co, 2022");
        assert_eq!(
            e.kind,
            FactKind::Role {
                org: "Kopi Co".into(),
                title: "Analyst".into(),
                dates: "2022".into()
            }
        );
        let e = s.update_role(role.id, "Kopi Co", "Analyst", "").unwrap();
        assert_eq!(e.text, "Analyst, Kopi Co");
    }

    #[test]
    fn update_role_rejects_blank_org_or_title() {
        let s = Store::open_in_memory().unwrap();
        let role = s.insert_fact(&nf(role_kind(), "r"), false).unwrap();
        for (org, title) in [("", "t"), ("o", "  "), (" ", "")] {
            assert!(matches!(
                s.update_role(role.id, org, title, "d"),
                Err(StoreError::Sql(_))
            ));
        }
        assert_eq!(s.facts().unwrap()[0].kind, role_kind());
    }

    #[test]
    fn update_role_on_non_role_is_not_found() {
        let s = Store::open_in_memory().unwrap();
        let skill = s.insert_fact(&nf(FactKind::Skill, "SQL"), false).unwrap();
        assert_eq!(
            s.update_role(skill.id, "o", "t", "d"),
            Err(StoreError::NotFound(skill.id))
        );
        assert_eq!(
            s.update_role(99, "o", "t", "d"),
            Err(StoreError::NotFound(99))
        );
    }

    #[test]
    fn delete_writes_tombstone_and_removes_bullets() {
        let s = Store::open_in_memory().unwrap();
        let role = s.insert_fact(&nf(role_kind(), "r"), false).unwrap();
        s.insert_fact(&nf(FactKind::Bullet { role: role.id }, "b"), false)
            .unwrap();
        s.delete_fact(role.id).unwrap();
        assert!(s.facts().unwrap().is_empty());
        assert_eq!(
            s.tombstones().unwrap(),
            vec![tombstone_key(&role_kind(), "r")]
        );
        assert_eq!(s.delete_fact(role.id), Err(StoreError::NotFound(role.id)));
    }

    #[test]
    fn bullet_with_unknown_role_is_rejected() {
        let s = Store::open_in_memory().unwrap();
        for id in [99, pending_role(0)] {
            let r = s.insert_fact(&nf(FactKind::Bullet { role: id }, "b"), false);
            assert_eq!(r, Err(StoreError::NotFound(id)));
        }
        let skill = s.insert_fact(&nf(FactKind::Skill, "SQL"), false).unwrap();
        let r = s.insert_fact(&nf(FactKind::Bullet { role: skill.id }, "b"), false);
        assert_eq!(r, Err(StoreError::NotFound(skill.id)));
    }
}
