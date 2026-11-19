//! Re-importing a CV or LinkedIn profile: compute what would change, then apply it.
//! Nothing the user edited, answered or deleted is overwritten or brought back.

use crate::profile::{
    match_key, normalise, pending_index, pending_role, tombstone_key, Fact, FactId, FactKind,
    NewFact, Source,
};
#[cfg(feature = "sqlite")]
use crate::{Store, StoreError};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Conflict {
    pub existing: FactId,
    pub incoming: NewFact,
}

/// A bullet in `added` names its role either by a stored id, or by `pending_role(k)` where `k`
/// indexes the sequence `conflicts[..].incoming` followed by `added`; that entry must be a Role
/// and is inserted before the bullet.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ImportReview {
    pub source: Source,
    pub added: Vec<NewFact>,
    pub updated: Vec<(FactId, NewFact)>,
    pub conflicts: Vec<Conflict>,
    pub gone: Vec<FactId>,
    pub kept_user: Vec<FactId>,
    pub unchanged: usize,
}

/// A bullet that names no role in the incoming slice gets this id, so `apply_import` fails on it.
const NO_ROLE: FactId = 0;

#[derive(Clone, Copy)]
enum RoleOutcome {
    Stored(FactId),
    Conflict(usize),
    New(usize),
    Dropped,
}

fn is_blank(f: &NewFact) -> bool {
    match &f.kind {
        FactKind::Role { org, title, .. } => {
            normalise(org).is_empty() || normalise(title).is_empty()
        }
        _ => normalise(&f.text).is_empty(),
    }
}

fn same_role_fields(a: &FactKind, b: &FactKind) -> bool {
    match (a, b) {
        (
            FactKind::Role { org, title, dates },
            FactKind::Role {
                org: o,
                title: t,
                dates: d,
            },
        ) => {
            normalise(org) == normalise(o)
                && normalise(title) == normalise(t)
                && normalise(dates) == normalise(d)
        }
        _ => false,
    }
}

struct Builder<'a> {
    source: Source,
    dead: HashSet<&'a str>,
    by_key: HashMap<String, Vec<&'a Fact>>,
    matched: HashSet<FactId>,
    seen: HashSet<String>,
    out: ImportReview,
}

impl<'a> Builder<'a> {
    fn stored(&self, key: &str) -> &[&'a Fact] {
        self.by_key.get(key).map_or(&[], Vec::as_slice)
    }

    /// `n` counts this role among the incoming roles at the same org: it pairs with the nth
    /// stored role there from the same source, else the nth from another source.
    fn role(&mut self, f: &NewFact, key: &str, n: usize) -> RoleOutcome {
        let hit = {
            let (same, other): (Vec<&Fact>, Vec<&Fact>) = self
                .stored(key)
                .iter()
                .partition(|c| c.source == self.source);
            same.get(n).or(other.get(n)).copied()
        };
        let Some(e) = hit else {
            self.out.added.push(f.clone());
            return RoleOutcome::New(self.out.added.len() - 1);
        };
        self.matched.insert(e.id);
        let same = same_role_fields(&e.kind, &f.kind);
        if same && (!e.user_owned || normalise(&e.text) == normalise(&f.text)) {
            self.out.unchanged += 1;
        } else if e.user_owned || e.source == Source::User {
            self.out.kept_user.push(e.id);
        } else if e.source == self.source {
            self.out.updated.push((e.id, f.clone()));
        } else {
            self.out.conflicts.push(Conflict {
                existing: e.id,
                incoming: f.clone(),
            });
            return RoleOutcome::Conflict(self.out.conflicts.len() - 1);
        }
        RoleOutcome::Stored(e.id)
    }

    /// Counts a fact that already exists; true when it did.
    fn is_known(&mut self, key: &str) -> bool {
        let ids: Vec<FactId> = self.stored(key).iter().map(|f| f.id).collect();
        self.matched.extend(&ids);
        let known = !ids.is_empty();
        if known {
            self.out.unchanged += 1;
        }
        known
    }

    /// First sight of an importable, not-forgotten fact; false for blanks, repeats and tombstones.
    fn fresh(&mut self, f: &NewFact, key: &str) -> bool {
        !is_blank(f) && !self.dead.contains(key) && self.seen.insert(key.to_string())
    }
}

pub fn review_import(
    existing: &[Fact],
    tombstones: &[String],
    incoming: &[NewFact],
    source: Source,
) -> ImportReview {
    let mut by_key: HashMap<String, Vec<&Fact>> = HashMap::new();
    for f in existing {
        by_key
            .entry(match_key(&f.kind, &f.text))
            .or_default()
            .push(f);
    }
    let mut b = Builder {
        source,
        dead: tombstones.iter().map(String::as_str).collect(),
        by_key,
        matched: HashSet::new(),
        seen: HashSet::new(),
        out: ImportReview {
            source,
            added: vec![],
            updated: vec![],
            conflicts: vec![],
            gone: vec![],
            kept_user: vec![],
            unchanged: 0,
        },
    };

    // Roles first: their outcome decides where each bullet attaches.
    let mut outcomes: HashMap<usize, RoleOutcome> = HashMap::new();
    let mut per_org: HashMap<String, usize> = HashMap::new();
    for (i, f) in incoming.iter().enumerate() {
        if !matches!(f.kind, FactKind::Role { .. }) {
            continue;
        }
        let key = match_key(&f.kind, &f.text);
        // A user-edited role at this org keeps pairing even though its pre-edit key is tombstoned.
        let forgotten = b.dead.contains(tombstone_key(&f.kind, &f.text).as_str())
            && !b.stored(&key).iter().any(|e| e.user_owned);
        let outcome = if is_blank(f) || forgotten {
            RoleOutcome::Dropped
        } else {
            let n = per_org.entry(key.clone()).or_insert(0);
            *n += 1;
            b.role(f, &key, *n - 1)
        };
        outcomes.insert(i, outcome);
    }
    let conflicts = b.out.conflicts.len();

    for f in incoming
        .iter()
        .filter(|f| !matches!(f.kind, FactKind::Role { .. } | FactKind::Bullet { .. }))
    {
        let key = match_key(&f.kind, &f.text);
        if b.fresh(f, &key) && !b.is_known(&key) {
            b.out.added.push(f.clone());
        }
    }

    for f in incoming {
        let FactKind::Bullet { role } = f.kind else {
            continue;
        };
        let key = match_key(&f.kind, &f.text);
        if !b.fresh(f, &key) || b.is_known(&key) {
            continue;
        }
        let role = if role < 0 {
            match pending_index(role).and_then(|i| outcomes.get(&i)) {
                Some(RoleOutcome::Stored(id)) => *id,
                Some(RoleOutcome::Conflict(j)) => pending_role(*j),
                Some(RoleOutcome::New(m)) => pending_role(conflicts + m),
                Some(RoleOutcome::Dropped) => continue,
                None => NO_ROLE,
            }
        } else {
            role
        };
        b.out.added.push(NewFact {
            kind: FactKind::Bullet { role },
            ..f.clone()
        });
    }

    let gone: Vec<&Fact> = existing
        .iter()
        .filter(|f| f.source == source && !f.user_owned && !b.matched.contains(&f.id))
        .filter(|f| !matches!(f.kind, FactKind::Told | FactKind::NotTrue))
        .collect();
    let gone_ids: HashSet<FactId> = gone.iter().map(|f| f.id).collect();
    // A role that still has a surviving bullet stays: deleting it would take that bullet along.
    let keeps_bullet = |role: FactId| {
        existing.iter().any(|f| {
            matches!(f.kind, FactKind::Bullet { role: r } if r == role) && !gone_ids.contains(&f.id)
        })
    };
    b.out.gone = gone
        .iter()
        .filter(|f| !(matches!(f.kind, FactKind::Role { .. }) && keeps_bullet(f.id)))
        .map(|f| f.id)
        .collect();
    b.out
}

#[cfg(feature = "sqlite")]
fn resolve_role(f: &NewFact, inserted: &[Option<FactId>]) -> Result<NewFact, StoreError> {
    match f.kind {
        FactKind::Bullet { role } if role < 0 => {
            let id = pending_index(role)
                .and_then(|k| inserted.get(k).copied().flatten())
                .ok_or(StoreError::NotFound(role))?;
            Ok(NewFact {
                kind: FactKind::Bullet { role: id },
                ..f.clone()
            })
        }
        _ => Ok(f.clone()),
    }
}

#[cfg(feature = "sqlite")]
pub fn apply_import(store: &Store, review: &ImportReview) -> Result<(), StoreError> {
    // Dropped without commit on any error, which rolls everything back.
    let tx = store.conn.unchecked_transaction()?;
    for (id, f) in &review.updated {
        let changed = match &f.kind {
            FactKind::Role { org, title, dates } => tx.execute(
                "UPDATE facts SET org = ?1, title = ?2, dates = ?3, text = ?4 WHERE id = ?5",
                rusqlite::params![org, title, dates, f.text, id],
            )?,
            _ => tx.execute(
                "UPDATE facts SET text = ?1 WHERE id = ?2",
                rusqlite::params![f.text, id],
            )?,
        };
        if changed == 0 {
            return Err(StoreError::NotFound(*id));
        }
    }
    for id in &review.gone {
        tx.execute("DELETE FROM facts WHERE parent = ?1", [id])?;
        tx.execute("DELETE FROM facts WHERE id = ?1", [id])?;
    }
    let mut inserted: Vec<Option<FactId>> = Vec::new();
    for c in &review.conflicts {
        let fact = store.insert_fact(&c.incoming, false)?;
        store.set_differs(fact.id, true)?;
        store.set_differs(c.existing, true)?;
        inserted.push(Some(fact.id));
    }
    for f in &review.added {
        let fact = store.insert_fact(&resolve_role(f, &inserted)?, false)?;
        inserted.push(matches!(fact.kind, FactKind::Role { .. }).then_some(fact.id));
    }
    Ok(tx.commit()?)
}

#[cfg(test)]
mod delete_tests;
#[cfg(test)]
mod tests;
