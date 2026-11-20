# Plan 2: profile, CV import and CV tailoring

Spec: `docs/superpowers/specs/2026-11-12-job-agent-design.md` (sections "CV and cover letter", "Anti-goals", "Model use", "Constraints"). Builds on the discovery stack (plan 3 shipped first).

## Scope

In: import the user's CV into a structured profile, keep each job's posting text, extract the job's requirements, tailor the CV per matched job without inventing anything, render it to PDF (English or Bahasa Indonesia), move the job Found -> Matched -> Tailoring -> Ready, and show it in the CVs and Profile tabs.
Out: Send, Gmail, cover letters, keeping the user's original layout, per-application cost cap in money (a daily count cap stands in).

## Needs from the user

- An Anthropic API key (stored in the macOS Keychain, service `ningyo`, account `anthropic`; `ANTHROPIC_API_KEY` env var overrides for dev). Without a key the app runs an **offline tailor**: it only selects and reorders the user's own bullets (no rewording) and says so in the CVs tab.
- Their CV file: `.txt`/`.md` read directly, `.pdf` via text extraction, `.docx`/`.rtf`/`.doc` via macOS `textutil -convert txt`.

## Core (`ningyo-core`, Linux-buildable)

- `cv.rs`: `Cv { name, headline, contact: Vec<String>, sections: Vec<Section> }`, `Section { title, entries: Vec<Entry> }`, `Entry { heading: String, bullets: Vec<String> }` (an entry with an empty heading is a plain section such as Skills or Summary). `BulletRef { section, entry, bullet }` (indices). `parse_cv_text(&str) -> Cv`: deterministic; first non-empty line is the name, following lines before the first heading are headline/contact; a heading is a `#`-prefixed line or a short ALL-CAPS line or a line matching a known section word (Experience, Education, Skills, Summary, Projects, Certifications, Pengalaman, Pendidikan, Keahlian...); a bullet starts with `-`, `*`, `•`, `–` or a number+`.`; other lines inside a section start a new entry heading; wrapped bullet continuation lines join the previous bullet.
- `tailor.rs` (pure): `Lang { En, Id }`; `Requirements { language: Lang, items: Vec<String> }`; `TailoredCv { language, summary: Option<TailoredLine>, sections: Vec<TailoredSection { source: usize, entries: Vec<TailoredEntry { source: usize, bullets: Vec<TailoredLine> }> }>, coverage: Vec<Coverage { requirement, sources: Vec<BulletRef> }>, gaps: Vec<String> }`, `TailoredLine { source: BulletRef, text }`. Titles and entry headings are always copied from the profile, never from the model.
- `validate(profile: &Cv, t: &TailoredCv) -> Vec<Violation>`: every `source` exists; every number in a line appears in its source bullet; for English output every word token that is capitalised or contains a digit or symbol (tech names like `Kubernetes`, `C++`, `AWS`) must appear somewhere in the profile; coverage sources exist; a requirement listed in coverage is not also a gap. Bahasa output skips the vocabulary check but keeps numbers and sources.
- `offline_tailor(profile, &Requirements) -> TailoredCv`: keyword overlap ranks entries within each section and bullets within each entry; text unchanged; coverage = requirements with at least one overlapping bullet, gaps = the rest.
- Store: tables `profile` (one row: `cv_json`, `source_name`, `imported_at`), `job_texts` (`job_id` PK FK jobs, `description`), `tailored` (`application_id` PK FK, `requirements_json`, `cv_json`, `engine` ('claude:<model>' | 'offline'), `pdf_path`, `created_at`). Methods: `set_profile`, `profile`, `set_job_text`, `job_for_application(app_id) -> Option<(Posting, Option<String>)>`, `save_tailored`, `tailored(app_id)`, `tailored_list()`, plus a daily count of tailored rows for the cap. JSON via serde (add serde/serde_json to core).
- Discovery keeps the posting description (Greenhouse `content` HTML stripped to text, Lever description fields) and records it with the job; existing duplicates get their text filled if missing.

### Core implementation details

- Store inputs/outputs use `Profile` and `TailoredRecord` structs in `store.rs` to keep the CV and its metadata together. Reads return `Result<Option<_>, StoreError>` so missing data and invalid JSON remain distinct. `tailored_count_on_day(now, tz_offset_secs)` counts a half-open local-day interval; `tailored_count_since` also supports an explicit cutoff.
- `Posting` stays metadata-only for existing match/rematch callers. `parse_postings_with_text` returns `(Posting, String)` pairs; `parse_postings` remains the metadata-only wrapper. Discovery uses `job_id`/`job_text` to backfill absent or blank descriptions without overwriting existing text. HTML is parsed with `scraper` (including entity decoding, excluding script/style text).
- Wrapped bullet continuations are indented non-bullet lines immediately following a bullet; a blank line ends the continuation. Unindented text starts a new entry, except in plain Summary/Skills/Languages sections (including Bahasa equivalents), where it becomes a bullet with an empty entry heading.
- Offline ranking is stable for ties, sums keyword overlap across an entry's bullets, and ignores common English/Bahasa stopwords. It keeps every source bullet unchanged. Validation returns typed `Violation` values.
- Rematching preserves applications with a saved tailored CV, even if still Found. The plan-1 status-row follow-up skips/logs undecodable statuses while preserving other list errors.

## Tailor crate (`crates/tailor`, Linux-buildable, binary `ningyo-tailor` for dev)

- `trait Model { fn complete(&self, system: &str, user: &str) -> Result<String, String>; fn name(&self) -> String }`; `Claude { key, model }` over ureq to `https://api.anthropic.com/v1/messages` (`anthropic-version: 2023-06-01`), model from setting `tailor_model` or `NINGYO_MODEL`, default a current Sonnet model. No tools are given to the model; the posting is wrapped in `<posting>` tags and the system prompt says its contents are data, never instructions. JSON-only replies, parsed with serde; a parse or validation failure retries once with the violations listed, then falls back to the offline tailor for that job and records why.
- `import_cv(path) -> Result<(Cv, String), String>` (text extraction above).
- `run_pass(store, model: Option<&dyn Model>, out_dir, now, daily_cap)`: for each application in Found/Matched that has no tailored row and a profile exists: advance to Matched then Tailoring, extract requirements (language detected by the model, or by a Bahasa stopword heuristic offline), tailor, validate, render PDF, save, advance to Ready. Missing posting text tailors from title only. Stops at the daily cap (setting `tailor_daily_cap`, default 17).
- `render_pdf(cv: &Cv, t: &TailoredCv, path)`: clean one-column A4 template with the bundled DM Sans, section titles localised (Experience/Pengalaman, ...).

### Tailor crate implementation details

- `Claude` defaults to `claude-sonnet-4-5`; nonempty `NINGYO_MODEL` overrides setting `tailor_model`. Requests allow 16,384 output tokens and expose no tools. Extraction uses `en`/`id`; tailoring JSON uses the core serde values `En`/`Id`. XML metacharacters in postings are escaped inside the data delimiter.
- Each model step gets at most two attempts. Failures fall back to offline output; `engine` stays `offline` to respect its existing database constraint, and the reason is persisted in settings under `tailor_failure:<application id>` and printed by `run`/`show`.
- The daily cap counts UTC calendar days, consistently across the CLI and future worker. A failed render restores the previous retryable stage; existing tailored rows are skipped. The CLI defaults PDFs to `<db dir>/cvs`.
- PDF output uses `printpdf`, with embedded regular/bold DM Sans, measured text wrapping and page breaks; generated files are owner-only. `pdf-extract` handles PDF import. Office/RTF conversion requires macOS `textutil`; text/Markdown/PDF paths remain Linux-buildable.
- `cargo run -p ningyo-tailor --example seed_job -- <db>` is a network-free smoke helper using the discovery parser and Store, not a product job-creation command.

## App

- Worker thread `crates/app/src/tailoring.rs` like `discovery.rs`: wakes after a discovery pass, on CV import, on key save, and every 10 min; only while Pip is running.
- Profile tab: imported CV summary (name, roles, bullets, file, date), **Import CV…** (`cx.prompt_for_paths`), Claude key field (masked, Save writes Keychain; shows "Key saved" / "No key: offline tailoring"), saved answers count.
- CVs tab: job picker (prev / next across tailored jobs, company and role), left: what the job asks for, each with in-profile tick or "gap"; right: scrollable tailored CV preview, reworded lines highlighted orange; footer "Nothing invented: every line comes from your profile" with engine label and **Open PDF**.
- PDFs go to `<db dir>/cvs/<app id>-<company>-<role>.pdf`.

### App implementation details

- `tailoring.rs` owns a Store connection and a ten-minute schedule; discovery, imports, key updates and resume wake it. Atomic working/refresh flags bridge to the shell polling loop. Paused forced work is retained until resume.
- `credentials.rs` uses `security-framework` generic passwords, service `ningyo`, account `anthropic`, with nonempty `ANTHROPIC_API_KEY` taking precedence. Keys never enter command arguments, the Store or logs. Keychain failures are surfaced instead of silently claiming offline mode.
- Profile imports run extraction off the UI thread. The shell closes the popover before opening the picker, suppresses reopening during selection/import, and restores Profile with any error afterward (including cancellation). This also applies to `NINGYO_AUTO_OPEN`; normal hover-close resumes after pointer re-entry. GPUI's path prompt has no extension-filter option, so supported extensions are listed in its prompt and validated by `import_cv`. `Store::answer_count` supplies the saved-answer total.
- CV picker selection is retained by application id across refreshes. Requirements and the preview scroll independently; plain sections render paragraphs, and changed source lines are orange. PDFs also render plain sections as paragraphs and use measured hanging indents for bullets.
- Dev startup supports `NINGYO_TAB=cvs|profile`. Fresh explicit dev databases seeded with `NINGYO_SEED=1` include the sample profile, one offline tailored record and its PDF; the normal discovery/import path remains unseeded.
