use crate::cv::Cv;
use crate::model::{Application, NewApplication, Question, Stage, Status};
use crate::tailor::{Requirements, TailoredCv};
use crate::{Posting, RecordedJob, Rules, Salary, SalaryInterval, Source, Watch};
use rusqlite::{params, Connection, ErrorCode, OptionalExtension, Row};
use std::fmt;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq)]
pub struct Profile {
    pub cv: Cv,
    pub source_name: String,
    pub imported_at: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct TailoredRecord {
    pub application_id: i64,
    pub requirements: Requirements,
    pub cv: TailoredCv,
    pub engine: String,
    pub pdf_path: String,
    pub created_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum StoreError {
    Corrupt,
    NotFound(i64),
    Sql(String),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct RematchReport {
    pub added: usize,
    pub removed: usize,
    pub kept_acted: usize,
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            StoreError::Corrupt => f.write_str("store file is corrupt"),
            StoreError::NotFound(id) => write!(f, "application {id} not found"),
            StoreError::Sql(msg) => write!(f, "store error: {msg}"),
        }
    }
}

impl std::error::Error for StoreError {}

impl From<rusqlite::Error> for StoreError {
    fn from(e: rusqlite::Error) -> StoreError {
        match &e {
            rusqlite::Error::SqliteFailure(f, _)
                if matches!(f.code, ErrorCode::NotADatabase | ErrorCode::DatabaseCorrupt) =>
            {
                StoreError::Corrupt
            }
            _ => StoreError::Sql(e.to_string()),
        }
    }
}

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

const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS applications (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    company TEXT NOT NULL,
    role TEXT NOT NULL,
    status_json TEXT NOT NULL,
    match_pct INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    submitted_at INTEGER,
    acknowledged INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS answers (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
CREATE TABLE IF NOT EXISTS rules (kind TEXT NOT NULL, position INTEGER NOT NULL, value TEXT NOT NULL, PRIMARY KEY(kind, position));
CREATE TABLE IF NOT EXISTS watch_list (source TEXT NOT NULL, token TEXT NOT NULL, name TEXT NOT NULL, PRIMARY KEY(source, token));
CREATE TABLE IF NOT EXISTS jobs (
 id INTEGER PRIMARY KEY, source TEXT NOT NULL, external_id TEXT NOT NULL,
 company TEXT NOT NULL, title TEXT NOT NULL, location TEXT NOT NULL, url TEXT NOT NULL,
 remote INTEGER NOT NULL, salary_min REAL, salary_max REAL, salary_currency TEXT,
 found_at INTEGER NOT NULL, application_id INTEGER REFERENCES applications(id),
 UNIQUE(source, external_id)
);
CREATE TABLE IF NOT EXISTS profile (
 id INTEGER PRIMARY KEY CHECK(id=1), cv_json TEXT NOT NULL,
 source_name TEXT NOT NULL, imported_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS job_texts (
 job_id INTEGER PRIMARY KEY REFERENCES jobs(id), description TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS tailored (
 application_id INTEGER PRIMARY KEY REFERENCES applications(id),
 requirements_json TEXT NOT NULL, cv_json TEXT NOT NULL,
 engine TEXT NOT NULL CHECK(engine='offline' OR engine GLOB 'claude:?*'),
 pdf_path TEXT NOT NULL, created_at INTEGER NOT NULL
);";

const COLUMNS: &str =
    "id, company, role, status_json, match_pct, updated_at, submitted_at, acknowledged, priority";

// Tagged string, not serde: `stage:<label>` or `needs:<resume label>|<key>|<prompt>`
// where `\` and `|` inside key/prompt are backslash-escaped.
fn encode_status(status: &Status) -> String {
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

fn stage_from_label(label: &str) -> Result<Stage, String> {
    ALL_STAGES
        .into_iter()
        .find(|s| s.label() == label)
        .ok_or_else(|| format!("unknown stage label {label:?}"))
}

fn split_unescaped(s: &str) -> Result<Vec<String>, String> {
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

fn decode_status(s: &str) -> Result<Status, String> {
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

fn read_application(row: &Row) -> rusqlite::Result<Application> {
    let raw: String = row.get(3)?;
    let status = decode_status(&raw).map_err(|msg| {
        rusqlite::Error::FromSqlConversionFailure(3, rusqlite::types::Type::Text, msg.into())
    })?;
    Ok(Application {
        id: row.get(0)?,
        company: row.get(1)?,
        role: row.get(2)?,
        status,
        match_pct: row.get(4)?,
        updated_at: row.get(5)?,
        submitted_at: row.get(6)?,
        acknowledged: row.get::<_, i64>(7)? != 0,
        priority: row.get(8)?,
    })
}

pub struct Store {
    conn: Connection,
}

fn json_error(error: serde_json::Error) -> StoreError {
    StoreError::Sql(format!("invalid stored JSON: {error}"))
}

type TailoredRow = (i64, String, String, String, String, i64);

fn read_tailored(row: &Row) -> rusqlite::Result<TailoredRow> {
    Ok((
        row.get(0)?,
        row.get(1)?,
        row.get(2)?,
        row.get(3)?,
        row.get(4)?,
        row.get(5)?,
    ))
}

fn decode_tailored(row: TailoredRow) -> Result<TailoredRecord, StoreError> {
    let (application_id, requirements, cv, engine, pdf_path, created_at) = row;
    Ok(TailoredRecord {
        application_id,
        requirements: serde_json::from_str(&requirements).map_err(json_error)?,
        cv: serde_json::from_str(&cv).map_err(json_error)?,
        engine,
        pdf_path,
        created_at,
    })
}

impl Store {
    pub fn set_profile(&self, profile: &Profile) -> Result<(), StoreError> {
        let json = serde_json::to_string(&profile.cv).map_err(json_error)?;
        self.conn.execute("INSERT INTO profile VALUES (1, ?1, ?2, ?3) ON CONFLICT(id) DO UPDATE SET cv_json=excluded.cv_json, source_name=excluded.source_name, imported_at=excluded.imported_at", params![json, profile.source_name, profile.imported_at])?;
        Ok(())
    }

    pub fn profile(&self) -> Result<Option<Profile>, StoreError> {
        let row = self
            .conn
            .query_row(
                "SELECT cv_json, source_name, imported_at FROM profile WHERE id=1",
                [],
                |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        row.map(|(json, source_name, imported_at)| {
            Ok(Profile {
                cv: serde_json::from_str(&json).map_err(json_error)?,
                source_name,
                imported_at,
            })
        })
        .transpose()
    }

    pub fn set_job_text(&self, job_id: i64, description: &str) -> Result<(), StoreError> {
        self.conn.execute("INSERT INTO job_texts VALUES (?1, ?2) ON CONFLICT(job_id) DO UPDATE SET description=excluded.description", params![job_id, description])?;
        Ok(())
    }

    pub fn job_id(&self, source: Source, external_id: &str) -> Result<Option<i64>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT id FROM jobs WHERE source=?1 AND external_id=?2",
                params![source.as_str(), external_id],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn job_text(&self, job_id: i64) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT description FROM job_texts WHERE job_id=?1",
                [job_id],
                |r| r.get(0),
            )
            .optional()?)
    }

    pub fn job_for_application(
        &self,
        app_id: i64,
    ) -> Result<Option<(Posting, Option<String>)>, StoreError> {
        let row = self.conn.query_row("SELECT source, external_id, company, title, location, url, remote, relocation, work_mode, salary_min, salary_max, salary_currency, salary_interval, description FROM jobs LEFT JOIN job_texts ON job_texts.job_id=jobs.id WHERE application_id=?1", [app_id], |r| {
            Ok((Posting {
                source: r.get::<_, String>(0)?.parse().map_err(|_| rusqlite::Error::InvalidQuery)?,
                external_id: r.get(1)?, company: r.get(2)?, title: r.get(3)?, location: r.get(4)?, url: r.get(5)?,
                remote: r.get(6)?, relocation: r.get(7)?, mode: r.get::<_, String>(8)?.parse().map_err(|_| rusqlite::Error::InvalidQuery)?,
                salary_min: r.get(9)?, salary_max: r.get(10)?, salary_currency: r.get(11)?,
                salary_interval: SalaryInterval::from_feed(&r.get::<_, String>(12)?),
            }, r.get(13)?))
        }).optional()?;
        Ok(row)
    }

    pub fn save_tailored(&self, record: &TailoredRecord) -> Result<(), StoreError> {
        let requirements = serde_json::to_string(&record.requirements).map_err(json_error)?;
        let cv = serde_json::to_string(&record.cv).map_err(json_error)?;
        self.conn.execute("INSERT INTO tailored VALUES (?1, ?2, ?3, ?4, ?5, ?6) ON CONFLICT(application_id) DO UPDATE SET requirements_json=excluded.requirements_json, cv_json=excluded.cv_json, engine=excluded.engine, pdf_path=excluded.pdf_path, created_at=excluded.created_at", params![record.application_id, requirements, cv, record.engine, record.pdf_path, record.created_at])?;
        Ok(())
    }

    pub fn tailored(&self, app_id: i64) -> Result<Option<TailoredRecord>, StoreError> {
        let row = self.conn.query_row("SELECT application_id, requirements_json, cv_json, engine, pdf_path, created_at FROM tailored WHERE application_id=?1", [app_id], read_tailored).optional()?;
        row.map(decode_tailored).transpose()
    }

    pub fn tailored_list(&self) -> Result<Vec<TailoredRecord>, StoreError> {
        let mut stmt = self.conn.prepare("SELECT application_id, requirements_json, cv_json, engine, pdf_path, created_at FROM tailored ORDER BY created_at DESC, application_id DESC")?;
        let rows = stmt.query_map([], read_tailored)?;
        rows.map(|row| decode_tailored(row?)).collect()
    }

    pub fn tailored_count_since(&self, since: i64) -> Result<u32, StoreError> {
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM tailored WHERE created_at>=?1",
            [since],
            |r| r.get(0),
        )?)
    }

    pub fn tailored_count_on_day(&self, now: i64, tz_offset_secs: i32) -> Result<u32, StoreError> {
        let offset = i64::from(tz_offset_secs);
        let start = (now.saturating_add(offset)).div_euclid(86_400) * 86_400 - offset;
        Ok(self.conn.query_row(
            "SELECT COUNT(*) FROM tailored WHERE created_at>=?1 AND created_at<?2",
            params![start, start.saturating_add(86_400)],
            |r| r.get(0),
        )?)
    }

    /// The file is made owner-only (0600) once it exists.
    pub fn open(path: &Path) -> Result<Store, StoreError> {
        use std::os::unix::fs::PermissionsExt;
        let store = Store::init(Connection::open(path)?)?;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
            .map_err(|e| StoreError::Sql(format!("cannot restrict {}: {e}", path.display())))?;
        Ok(store)
    }

    pub fn open_in_memory() -> Result<Store, StoreError> {
        Store::init(Connection::open_in_memory()?)
    }

    fn init(mut conn: Connection) -> Result<Store, StoreError> {
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        conn.execute_batch("PRAGMA foreign_keys = ON;")?;
        conn.execute_batch(SCHEMA)?;
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        for (table, column, definition) in [
            ("applications", "priority", "INTEGER NOT NULL DEFAULT 0"),
            ("applications", "user_touched", "INTEGER NOT NULL DEFAULT 1"),
            ("jobs", "work_mode", "TEXT NOT NULL DEFAULT 'any'"),
            ("jobs", "relocation", "INTEGER NOT NULL DEFAULT 0"),
            (
                "jobs",
                "salary_interval",
                "TEXT NOT NULL DEFAULT 'per-year-salary'",
            ),
        ] {
            let columns = tx
                .prepare(&format!("PRAGMA table_info({table})"))?
                .query_map([], |r| r.get::<_, String>(1))?
                .collect::<Result<Vec<_>, _>>()?;
            if !columns.iter().any(|name| name == column) {
                tx.execute_batch(&format!(
                    "ALTER TABLE {table} ADD COLUMN {column} {definition}"
                ))?;
            }
        }
        tx.commit()?;
        Ok(Store { conn })
    }

    pub fn rules(&self) -> Result<Rules, StoreError> {
        let mut rules = Rules::default();
        let mut amount = None;
        let mut currency = String::new();
        let mut abroad_amount = None;
        let mut abroad_currency = String::new();
        let mut stmt = self
            .conn
            .prepare("SELECT kind, value FROM rules ORDER BY position")?;
        for row in stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))? {
            let (kind, value) = row?;
            match kind.as_str() {
                "role" => rules.roles.push(value),
                "location" => rules.locations.push(value),
                "skip" => rules.skipped_companies.push(value),
                "mode" => rules.mode = value.parse().map_err(StoreError::Sql)?,
                "amount" => {
                    amount = Some(
                        value
                            .parse::<f64>()
                            .map_err(|e| StoreError::Sql(e.to_string()))?,
                    )
                }
                "currency" => currency = value,
                "abroad_amount" => {
                    abroad_amount = Some(
                        value
                            .parse::<f64>()
                            .map_err(|e| StoreError::Sql(e.to_string()))?,
                    )
                }
                "abroad_currency" => abroad_currency = value,
                "prefer_remote" => rules.prefer_remote = value == "1",
                "prefer_relocation" => rules.prefer_relocation = value == "1",
                _ => {}
            }
        }
        rules.min_salary = amount.map(|amount| Salary { amount, currency });
        rules.min_salary_abroad = abroad_amount.map(|amount| Salary {
            amount,
            currency: abroad_currency,
        });
        Ok(rules)
    }

    pub fn set_rules(&self, rules: &Rules) -> Result<(), StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        self.write_rules(rules)?;
        tx.commit()?;
        Ok(())
    }

    fn write_rules(&self, rules: &Rules) -> Result<(), StoreError> {
        let tx = &self.conn;
        tx.execute("DELETE FROM rules", [])?;
        for (kind, values) in [
            ("role", &rules.roles),
            ("location", &rules.locations),
            ("skip", &rules.skipped_companies),
        ] {
            for (i, value) in values.iter().enumerate() {
                tx.execute(
                    "INSERT INTO rules VALUES (?1, ?2, ?3)",
                    params![kind, i as i64, value],
                )?;
            }
        }
        tx.execute(
            "INSERT INTO rules VALUES ('mode', 0, ?1)",
            [rules.mode.as_str()],
        )?;
        if let Some(salary) = &rules.min_salary {
            tx.execute(
                "INSERT INTO rules VALUES ('amount', 0, ?1)",
                [salary.amount.to_string()],
            )?;
            tx.execute(
                "INSERT INTO rules VALUES ('currency', 0, ?1)",
                [&salary.currency],
            )?;
        }
        if let Some(salary) = &rules.min_salary_abroad {
            tx.execute(
                "INSERT INTO rules VALUES ('abroad_amount', 0, ?1)",
                [salary.amount.to_string()],
            )?;
            tx.execute(
                "INSERT INTO rules VALUES ('abroad_currency', 0, ?1)",
                [&salary.currency],
            )?;
        }
        for (kind, enabled) in [
            ("prefer_remote", rules.prefer_remote),
            ("prefer_relocation", rules.prefer_relocation),
        ] {
            tx.execute(
                "INSERT INTO rules VALUES (?1, 0, ?2)",
                params![kind, if enabled { "1" } else { "0" }],
            )?;
        }
        Ok(())
    }

    pub fn add_watch(&self, watch: &Watch) -> Result<(), StoreError> {
        self.conn.execute("INSERT INTO watch_list VALUES (?1, ?2, ?3) ON CONFLICT(source, token) DO UPDATE SET name=excluded.name", params![watch.source.as_str(), watch.token, watch.name])?;
        Ok(())
    }

    pub fn remove_watch(&self, source: Source, token: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "DELETE FROM watch_list WHERE source=?1 AND token=?2",
            params![source.as_str(), token],
        )?;
        Ok(())
    }

    pub fn watch_list(&self) -> Result<Vec<Watch>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT source, token, name FROM watch_list ORDER BY source, token")?;
        let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get(1)?, r.get(2)?)))?;
        rows.map(|r| {
            let (source, token, name) = r?;
            Ok(Watch {
                source: source.parse().map_err(StoreError::Sql)?,
                token,
                name,
            })
        })
        .collect()
    }

    pub fn record_job(
        &self,
        job: &Posting,
        match_pct: Option<u8>,
        now: i64,
    ) -> Result<Option<RecordedJob>, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        let changed = tx.execute("INSERT INTO jobs (source, external_id, company, title, location, url, remote, salary_min, salary_max, salary_currency, found_at, relocation, salary_interval, work_mode) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14) ON CONFLICT(source, external_id) DO NOTHING", params![job.source.as_str(), job.external_id, job.company, job.title, job.location, job.url, job.remote, job.salary_min, job.salary_max, job.salary_currency, now, job.relocation, job.salary_interval.as_str(), job.mode.as_str()])?;
        if changed == 0 {
            return Ok(None);
        }
        let id = tx.last_insert_rowid();
        let application = match match_pct {
            Some(match_pct) => {
                let mut app = self.insert(
                    &NewApplication {
                        company: job.company.clone(),
                        role: job.title.clone(),
                        match_pct,
                    },
                    now,
                )?;
                let rules = self.rules()?;
                app.priority = u8::from(rules.prefer_remote && job.remote)
                    | (u8::from(rules.prefer_relocation && job.relocation) << 1);
                tx.execute(
                    "UPDATE applications SET priority=?1, user_touched=0 WHERE id=?2",
                    params![app.priority, app.id],
                )?;
                tx.execute(
                    "UPDATE jobs SET application_id=?1 WHERE id=?2",
                    params![app.id, id],
                )?;
                Some(app)
            }
            None => None,
        };
        tx.commit()?;
        Ok(Some(RecordedJob { id, application }))
    }

    pub fn rematch(
        &self,
        new_rules: Option<&Rules>,
        now: i64,
        matcher: impl Fn(&Posting, &Rules) -> Option<u8>,
    ) -> Result<RematchReport, StoreError> {
        let tx = self.conn.unchecked_transaction()?;
        if let Some(rules) = new_rules {
            self.write_rules(rules)?;
        }
        let rules = self.rules()?;
        let jobs = tx.prepare("SELECT id, source, external_id, company, title, location, url, remote, relocation, work_mode, salary_min, salary_max, salary_currency, salary_interval, application_id FROM jobs")?
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, Posting {
                source: r.get::<_, String>(1)?.parse().map_err(|_| rusqlite::Error::InvalidQuery)?,
                external_id: r.get(2)?, company: r.get(3)?, title: r.get(4)?,
                location: r.get(5)?, url: r.get(6)?, remote: r.get(7)?, relocation: r.get(8)?,
                mode: r.get::<_, String>(9)?.parse().map_err(|_| rusqlite::Error::InvalidQuery)?,
                salary_min: r.get(10)?, salary_max: r.get(11)?, salary_currency: r.get(12)?,
                salary_interval: SalaryInterval::from_feed(&r.get::<_, String>(13)?),
            }, r.get::<_, Option<i64>>(14)?)))?
            .collect::<Result<Vec<_>, _>>()?;
        let mut report = RematchReport::default();
        for (job_id, job, application_id) in jobs {
            let matched = matcher(&job, &rules);
            let priority = u8::from(rules.prefer_remote && job.remote)
                | (u8::from(rules.prefer_relocation && job.relocation) << 1);
            if let Some(id) = application_id {
                let untouched: bool = tx.query_row(
                    "SELECT user_touched=0 AND status_json='stage:Found' AND submitted_at IS NULL AND acknowledged=0 AND NOT EXISTS(SELECT 1 FROM tailored WHERE application_id=applications.id) FROM applications WHERE id=?1",
                    [id], |r| r.get(0),
                )?;
                if matched.is_none() && untouched {
                    tx.execute("UPDATE jobs SET application_id=NULL WHERE id=?1", [job_id])?;
                    tx.execute("DELETE FROM applications WHERE id=?1", [id])?;
                    report.removed += 1;
                } else {
                    tx.execute("UPDATE applications SET match_pct=COALESCE(?1, match_pct), priority=?2 WHERE id=?3", params![matched, priority, id])?;
                    if !untouched {
                        report.kept_acted += 1;
                    }
                }
            } else if let Some(match_pct) = matched {
                let app = self.insert(
                    &NewApplication {
                        company: job.company,
                        role: job.title,
                        match_pct,
                    },
                    now,
                )?;
                tx.execute(
                    "UPDATE applications SET priority=?1, user_touched=0 WHERE id=?2",
                    params![priority, app.id],
                )?;
                tx.execute(
                    "UPDATE jobs SET application_id=?1 WHERE id=?2",
                    params![app.id, job_id],
                )?;
                report.added += 1;
            }
        }
        tx.commit()?;
        Ok(report)
    }

    pub fn insert(&self, new: &NewApplication, now: i64) -> Result<Application, StoreError> {
        let status = Status::InStage(Stage::Found);
        self.conn.execute(
            "INSERT INTO applications (company, role, status_json, match_pct, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                new.company,
                new.role,
                encode_status(&status),
                new.match_pct,
                now
            ],
        )?;
        Ok(Application {
            id: self.conn.last_insert_rowid(),
            company: new.company.clone(),
            role: new.role.clone(),
            status,
            match_pct: new.match_pct,
            updated_at: now,
            submitted_at: None,
            acknowledged: false,
            priority: 0,
        })
    }

    pub fn list(&self) -> Result<Vec<Application>, StoreError> {
        let sql = format!("SELECT {COLUMNS} FROM applications ORDER BY (priority > 0) DESC, updated_at DESC, id DESC");
        let mut stmt = self.conn.prepare(&sql)?;
        let rows = stmt.query_map([], read_application)?;
        let mut apps = Vec::new();
        for row in rows {
            match row {
                Ok(app) => apps.push(app),
                Err(rusqlite::Error::FromSqlConversionFailure(3, _, error)) => {
                    eprintln!("store: skipping application with undecodable status: {error}");
                }
                Err(error) => return Err(error.into()),
            }
        }
        Ok(apps)
    }

    pub fn set_status(
        &self,
        id: i64,
        status: &Status,
        now: i64,
    ) -> Result<Application, StoreError> {
        let is_submitted = *status == Status::InStage(Stage::Submitted);
        let changed = self.conn.execute(
            "UPDATE applications SET status_json = ?1, updated_at = ?2, user_touched = 1,
             submitted_at = CASE WHEN ?3 THEN COALESCE(submitted_at, ?2) ELSE submitted_at END
             WHERE id = ?4",
            params![encode_status(status), now, is_submitted, id],
        )?;
        if changed == 0 {
            return Err(StoreError::NotFound(id));
        }
        let sql = format!("SELECT {COLUMNS} FROM applications WHERE id = ?1");
        Ok(self.conn.query_row(&sql, [id], read_application)?)
    }

    pub fn acknowledge(&self, id: i64) -> Result<(), StoreError> {
        match self.conn.execute(
            "UPDATE applications SET acknowledged = 1, user_touched = 1 WHERE id = ?1",
            [id],
        )? {
            0 => Err(StoreError::NotFound(id)),
            _ => Ok(()),
        }
    }

    pub fn save_answer(&self, key: &str, value: &str) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO answers (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [key, value],
        )?;
        Ok(())
    }

    pub fn answer_count(&self) -> Result<u32, StoreError> {
        Ok(self
            .conn
            .query_row("SELECT COUNT(*) FROM answers", [], |row| row.get(0))?)
    }

    pub fn answer(&self, key: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row("SELECT value FROM answers WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn set_running(&self, running: bool) -> Result<(), StoreError> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES ('running', ?1)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            [if running { "1" } else { "0" }],
        )?;
        Ok(())
    }

    pub fn setting(&self, key: &str) -> Result<Option<String>, StoreError> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<(), StoreError> {
        self.conn.execute("INSERT INTO settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![key, value])?;
        Ok(())
    }

    pub fn is_running(&self) -> Result<bool, StoreError> {
        let value: Option<String> = self
            .conn
            .query_row(
                "SELECT value FROM settings WHERE key = 'running'",
                [],
                |r| r.get(0),
            )
            .optional()?;
        Ok(value.as_deref() != Some("0"))
    }
}

/// `PRAGMA quick_check` answers `ok` for a healthy file and one row per problem otherwise.
fn check_verdict(first_row: &str) -> Result<(), StoreError> {
    if first_row == "ok" {
        Ok(())
    } else {
        Err(StoreError::Corrupt)
    }
}

const SIDECARS: [&str; 4] = ["", "-journal", "-wal", "-shm"];
const MAX_CORRUPT_COPIES: u32 = 1000;

/// Creates `path` (and missing parents) with mode 0700. An existing directory is left alone
/// unless `tighten_existing` (the caller vouches it is the app's own default directory); then a
/// group/other-accessible mode becomes 0700. Symlinks and non-directories are never touched.
pub fn ensure_private_dir(path: &Path, tighten_existing: bool) -> std::io::Result<()> {
    use std::os::unix::fs::{DirBuilderExt, PermissionsExt};
    match std::fs::symlink_metadata(path) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => std::fs::DirBuilder::new()
            .recursive(true)
            .mode(0o700)
            .create(path),
        Err(e) => Err(e),
        Ok(meta) => {
            if tighten_existing && meta.is_dir() && meta.permissions().mode() & 0o077 != 0 {
                std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o700))?;
            }
            Ok(())
        }
    }
}

/// `<file><ext><suffix>` next to `path`.
fn sibling(path: &Path, ext: &str, suffix: &str) -> PathBuf {
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    path.with_file_name(format!("{name}{ext}{suffix}"))
}

/// First `.corrupt-<now>`, `.corrupt-<now>-1`, ... under which neither the file nor any sidecar
/// would overwrite earlier evidence.
fn corrupt_suffix(path: &Path, now: i64) -> Result<String, StoreError> {
    (0..MAX_CORRUPT_COPIES)
        .map(|n| {
            if n == 0 {
                format!(".corrupt-{now}")
            } else {
                format!(".corrupt-{now}-{n}")
            }
        })
        .find(|suffix| {
            SIDECARS
                .iter()
                .all(|ext| !sibling(path, ext, suffix).exists())
        })
        .ok_or_else(|| StoreError::Sql("too many .corrupt files".into()))
}

/// Moves the file and its `-journal`/`-wal`/`-shm` sidecars aside together, so a stale journal
/// can never be replayed into the fresh database. Returns the moved main file.
fn move_aside(path: &Path, now: i64) -> Result<PathBuf, StoreError> {
    let suffix = corrupt_suffix(path, now)?;
    for ext in SIDECARS.iter().rev() {
        let from = sibling(path, ext, "");
        if from.exists() {
            std::fs::rename(&from, sibling(path, ext, &suffix))
                .map_err(|e| StoreError::Sql(format!("cannot move corrupt store aside: {e}")))?;
        }
    }
    Ok(sibling(path, "", &suffix))
}

/// Opens the store, creating missing parent directories (see `ensure_private_dir`). A file that is not a database or
/// fails `PRAGMA quick_check` is renamed aside (bytes kept) and replaced with a fresh store.
pub fn open_or_reset(
    path: &Path,
    now: i64,
    tighten_existing_dir: bool,
) -> Result<Store, StoreError> {
    if let Some(dir) = path.parent() {
        ensure_private_dir(dir, tighten_existing_dir)
            .map_err(|e| StoreError::Sql(format!("cannot create {}: {e}", dir.display())))?;
    }
    let opened = Store::open(path).and_then(|store| {
        let first: String = store
            .conn
            .query_row("PRAGMA quick_check", [], |r| r.get(0))?;
        check_verdict(&first).map(|()| store)
    });
    match opened {
        Err(StoreError::Corrupt) => {
            let moved = move_aside(path, now)?;
            eprintln!(
                "warning: store at {} is corrupt; moved to {} and starting fresh",
                path.display(),
                moved.display()
            );
            Store::open(path)
        }
        other => other,
    }
}

#[cfg(test)]
mod tests;
