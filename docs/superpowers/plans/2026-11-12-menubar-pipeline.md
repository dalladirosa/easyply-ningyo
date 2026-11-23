# Menu Bar App and Pipeline Implementation Plan (Plan 1 of 4)

> **For agentic workers:** REQUIRED SUB-SKILL: Use superpowers:subagent-driven-development (recommended) or superpowers:executing-plans to implement this plan task-by-task. Steps use checkbox (`- [ ]`) syntax for tracking.

**Goal:** A native macOS menu bar app (Rust + GPUI) whose icon shows agent state and whose hover popover shows the application pipeline and lets the user answer a "needs you" question inline, running on locally stored sample data.

**Architecture:** Two crates. `ningyo-core` is pure logic and SQLite storage with no GUI, fully unit-tested. `ningyo-app` owns the `tray-icon` menu bar icon, the GPUI popover window and the pointer-polling hover logic, and is thin over core view-models. No agent, no network in this plan; a seed command fills the store with placeholder jobs.

**Tech Stack:** Rust (stable), `gpui` 0.2.2 (feature `runtime_shaders`), `tray-icon` 0.26.1, `core-graphics` 0.24, `rusqlite` (feature `bundled`).

**Spec:** `docs/superpowers/specs/2026-11-12-job-agent-design.md`. Visual reference: `docs/superpowers/specs/assets/2026-11-12-job-agent-popover-mockup.html`. Working spike with the hover mechanism: `spike/gpui-menubar/` (copy ideas, not code structure; it is throwaway).

**Out of this plan (later plans):** profile and CV upload and tailoring (plan 2), rules tab and job discovery (plan 3), Send mechanics and Gmail status tracking (plan 4). The "Rules", "CVs" and "Profile" tabs render as empty placeholders here.

## Global Constraints

- Target macOS 14 or later. Apple Silicon and Intel both fine.
- Pin `gpui = "=0.2.2"` with `features = ["runtime_shaders"]` (builds without Xcode), `tray-icon = "=0.26.1"`. GPUI's API changes often; do not float versions.
- Check the licence of any `gpui-component` part before using it (some parts are GPL v3). This plan does not use it.
- Popover width 720 px, background `#050506`, accent orange `#ff9a3c`, good-news green `#34d399`, rejected red `#f87171`, card `#101014`, chip/inactive `#26262b`, text `#f4f4f5`, muted text `#9a9aa3`. Font Outfit if present, else system.
- Popover opens on pointer hover over the icon, stays while the pointer is inside the icon or popover, closes after 400 ms outside. Pointer polled every 30 ms.
- Tray rect is in physical pixels; convert to points with the real display scale factor (the spike hard-coded 2).
- Status names, exactly: Found, Matched, Tailoring, Ready, Submitted, Waiting, Interview, Rejected, Skipped, and Needs you.
- Immutable data: core types are never mutated in place; transitions return new values.
- Files focused, under 400 lines. Core logic test coverage 80 percent or more (`cargo test -p ningyo-core`).
- No secrets in this plan. Store lives at `~/Library/Application Support/ningyo/ningyo.sqlite3`.
- Commit steps run only after the user has said commits are OK. Message format `type: description`.

## Review Focus

Failure modes the spec implies that no feature task names; each has a test in the owning task (named in brackets):

1. Zero applications: ring, bars and list render with no divide-by-zero or panic, and the icon is Idle. [Task 4, Task 7]
2. Two or more "needs you" at once: badge shows the total, the banner shows the oldest, the rest are queued, not lost. [Task 2, Task 7]
3. Pointer jitter at the zone edge and negative coordinates (monitor left of or above the main one): no open/close flapping, no crash. [Task 5]
4. Very long company or role names, and non-Latin text: truncated with "…" without breaking the row. [Task 7]
5. Database file corrupt or unreadable at launch: the app moves it aside, starts a fresh store and says so in the log; it never silently drops data and never crashes. [Task 3]

## File Structure

```
Cargo.toml                          workspace
crates/core/Cargo.toml
crates/core/src/lib.rs              re-exports
crates/core/src/model.rs            Stage, Status, Question, Application, NewApplication, ModelError
crates/core/src/icon_state.rs       IconState and icon_state()
crates/core/src/summary.rs          DaySummary
crates/core/src/store.rs            Store (SQLite), StoreError, open_or_reset
crates/core/src/fixtures.rs         sample_applications()
crates/core/src/view_model.rs       PipelineVm, NeedsYouVm, chip labels, truncate()
crates/app/Cargo.toml
crates/app/src/main.rs              boot, wiring, event loop
crates/app/src/hover.rs             Zone, HoverTracker, HoverAction (pure)
crates/app/src/tray_icon_art.rs     render_icon()
crates/app/src/tray.rs              TrayIcon creation and updates, display scale
crates/app/src/popover/mod.rs       PopoverView (tabs, root)
crates/app/src/popover/theme.rs     colour constants
crates/app/src/popover/pipeline.rs  Pipeline tab
crates/app/src/popover/needs_you.rs banner and answer field
scripts/dev/approach_icon.py        copy of spike/gpui-menubar/tools/approach_icon.py
scripts/dev/glide.py                copy of spike/gpui-menubar/tools/glide.py
```

---

### Task 1: Workspace and model types

**Files:**
- Create: `Cargo.toml`, `crates/core/Cargo.toml`, `crates/core/src/lib.rs`, `crates/core/src/model.rs`
- Test: inline `#[cfg(test)]` in `crates/core/src/model.rs`

**Interfaces:**
- Produces (`ningyo_core::model`):
  - `enum Stage { Found, Matched, Tailoring, Ready, Submitted, Waiting, Interview, Rejected, Skipped }` (`Clone, Copy, Debug, PartialEq, Eq`), `Stage::label(self) -> &'static str` returning the exact names, `Stage::next(self) -> Option<Stage>` (Found, Matched, Tailoring, Ready, Submitted, Waiting, then `None`; Interview, Rejected and Skipped also `None`). `Skipped` is the user's own "drop this job" choice (my call; the spec has no such stage).
  - `struct Question { pub key: String, pub prompt: String }`
  - `enum Status { InStage(Stage), NeedsYou { resume_at: Stage, question: Question } }`
  - `Status::advance(&self) -> Result<Status, ModelError>` (InStage only, next stage; `NeedsYou` or terminal stage returns `Err`).
  - `Status::ask(&self, q: Question) -> Result<Status, ModelError>` allowed only from Found..=Ready; from Submitted or later returns `Err(ModelError::AlreadySubmitted)`.
  - `Status::answered(&self) -> Result<Status, ModelError>`: `NeedsYou` becomes `InStage(resume_at)`.
  - `Status::with_outcome(&self, outcome: Stage) -> Result<Status, ModelError>`: only from `InStage(Waiting)` and only to `Interview` or `Rejected`.
  - `struct Application { pub id: i64, pub company: String, pub role: String, pub status: Status, pub match_pct: u8, pub updated_at: i64, pub submitted_at: Option<i64>, pub acknowledged: bool }` (`Clone, Debug, PartialEq`).
  - `struct NewApplication { pub company: String, pub role: String, pub match_pct: u8 }`.
  - `enum ModelError { InvalidTransition, AlreadySubmitted }` implementing `std::error::Error`.

- [ ] **Step 1: Create the workspace.** Root `Cargo.toml` with `[workspace] members = ["crates/core"]`, `exclude = ["spike"]`, `resolver = "2"` (Task 5 adds `crates/app` to members). `crates/core/Cargo.toml` named `ningyo-core`, edition 2021, dependency `rusqlite = { version = "0.32", features = ["bundled"] }` (added now; used in Task 3). Add a root `.gitignore` is already present (`/target`, `.superpowers/`).
- [ ] **Step 2: Write failing tests** in `model.rs`:
  - `stage_labels_are_exact`: `Stage::Tailoring.label() == "Tailoring"` for all nine stages.
  - `advance_walks_found_to_waiting`: starting `InStage(Found)`, five `advance()` calls give `InStage(Waiting)`; a sixth returns `Err(InvalidTransition)`.
  - `ask_pauses_and_answered_resumes`: `InStage(Tailoring).ask(q)` is `NeedsYou { resume_at: Tailoring, .. }`; `.answered()` is `InStage(Tailoring)`.
  - `cannot_ask_after_submit`: `InStage(Submitted).ask(q) == Err(AlreadySubmitted)`.
  - `outcome_only_from_waiting`: `InStage(Waiting).with_outcome(Interview)` is `InStage(Interview)`; from `InStage(Ready)` it is `Err`; `with_outcome(Tailoring)` is `Err`.
  - `advance_does_not_mutate`: the original value is unchanged after `advance()`.
- [ ] **Step 3: Run `cargo test -p ningyo-core`.** Expected: FAIL (types undefined).
- [ ] **Step 4: Implement** the types and methods above in `model.rs`; re-export from `lib.rs`.
- [ ] **Step 5: Run `cargo test -p ningyo-core`.** Expected: all pass.
- [ ] **Step 6: Commit** `feat: add application status model`.

### Task 2: Icon state

**Files:**
- Create: `crates/core/src/icon_state.rs`
- Modify: `crates/core/src/lib.rs`

**Interfaces:**
- Consumes: `Application`, `Status`, `Stage` from Task 1.
- Produces: `enum IconState { Idle, Working, NeedsYou(u32), GoodNews }` (`Clone, Copy, Debug, PartialEq, Eq`) and `pub fn icon_state(apps: &[Application], running: bool) -> IconState`.
- Rule (my call, spec is silent on precedence): not running gives `Idle`. Otherwise `NeedsYou(n)` where n is the number of `Status::NeedsYou` applications, if n is above zero; else `GoodNews` if any application is `InStage(Interview)` with `acknowledged == false`; else `Working` if any is in Found, Matched or Tailoring; else `Idle`.

- [ ] **Step 1: Write failing tests** (build `Application` with a small helper `app(status)`):
  - `empty_is_idle`: `icon_state(&[], true) == Idle`.
  - `two_questions_count_both`: two `NeedsYou` apps give `NeedsYou(2)` (Review Focus 2).
  - `needs_you_outranks_good_news`.
  - `unacknowledged_interview_is_good_news`; acknowledged interview is `Idle`.
  - `tailoring_is_working`; `submitted_only_is_idle`.
  - `paused_is_idle_even_with_questions`.
- [ ] **Step 2: Run** `cargo test -p ningyo-core icon_state`. Expected: FAIL.
- [ ] **Step 3: Implement** `icon_state` in `icon_state.rs`.
- [ ] **Step 4: Run** the same command. Expected: pass.
- [ ] **Step 5: Commit** `feat: derive menu bar icon state`.

### Task 3: SQLite store, answers, settings, corrupt-file recovery

**Files:**
- Create: `crates/core/src/store.rs`, `crates/core/src/fixtures.rs`
- Modify: `crates/core/src/lib.rs`

**Interfaces:**
- Consumes: Task 1 types.
- Produces (`ningyo_core::store`):
  - `struct Store`; `Store::open(path: &Path) -> Result<Store, StoreError>`, `Store::open_in_memory() -> Result<Store, StoreError>`.
  - `Store::insert(&self, new: &NewApplication, now: i64) -> Result<Application, StoreError>` (status `InStage(Found)`).
  - `Store::list(&self) -> Result<Vec<Application>, StoreError>` ordered by `updated_at` descending.
  - `Store::set_status(&self, id: i64, status: &Status, now: i64) -> Result<Application, StoreError>` (sets `submitted_at = now` the first time status becomes `InStage(Submitted)`).
  - `Store::acknowledge(&self, id: i64) -> Result<(), StoreError>`.
  - `Store::save_answer(&self, key: &str, value: &str) -> Result<(), StoreError>`, `Store::answer(&self, key: &str) -> Result<Option<String>, StoreError>`.
  - `Store::set_running(&self, running: bool)`, `Store::is_running(&self) -> Result<bool, StoreError>` (default true).
  - `fn open_or_reset(path: &Path, now: i64) -> Result<Store, StoreError>`: if `open` fails with `StoreError::Corrupt`, renames the file to `<name>.corrupt-<now>` and opens a fresh store; logs a warning with `eprintln!`.
  - `enum StoreError { Corrupt, NotFound(i64), Sql(String) }`.
  - `fixtures::sample_applications() -> Vec<NewApplication>`: 8 placeholder jobs (made-up companies such as "Kopi Studio", "Northwind Labs", "Bluebird Retail", "Mangrove Pay", "Tidal Health"), `match_pct` between 60 and 98.

- [ ] **Step 1: Write failing tests** in `store.rs`:
  - `insert_then_list_round_trips` (status `InStage(Found)`, `acknowledged == false`).
  - `set_status_persists_needs_you_with_question`: store `NeedsYou` with question key `"salary"`, reload, equal.
  - `submitted_at_set_once`: moving to Submitted sets it; a later `set_status` to Waiting keeps the same `submitted_at`.
  - `set_status_unknown_id_is_not_found`.
  - `answers_round_trip_and_overwrite`: `answer("salary")` is `None`, then `Some("18.000.000")` after save, then overwritten value.
  - `running_defaults_true_and_persists`.
  - `corrupt_file_is_moved_aside` (Review Focus 5): write garbage bytes to a temp file, `open_or_reset` succeeds, the original is renamed to `.corrupt-<now>` and still contains the garbage, the new store lists empty.
  - `list_empty_is_ok`.
- [ ] **Step 2: Run** `cargo test -p ningyo-core store`. Expected: FAIL.
- [ ] **Step 3: Implement** the store with `rusqlite`. Schema: `applications(id, company, role, status_json, match_pct, updated_at, submitted_at, acknowledged)`, `answers(key PRIMARY KEY, value)`, `settings(key PRIMARY KEY, value)`. Serialise `Status` to a small tagged string (no serde dependency: `"stage:<label>"` or `"needs:<label>|<key>|<prompt>"`, with `|` escaped). Detect corruption by mapping `SQLITE_NOTADB` and `SQLITE_CORRUPT` to `StoreError::Corrupt`. Use a temp dir from `std::env::temp_dir()` for file tests.
- [ ] **Step 4: Run** the same command. Expected: pass.
- [ ] **Step 5: Commit** `feat: add local store with answers and recovery`.

### Task 4: Day summary and view-models

**Files:**
- Create: `crates/core/src/summary.rs`, `crates/core/src/view_model.rs`
- Modify: `crates/core/src/lib.rs`

**Interfaces:**
- Consumes: Task 1 types.
- Produces:
  - `struct DaySummary { pub applied_today: u32, pub goal: u32, pub waiting: u32, pub interviews: u32, pub rejected: u32, pub week: [u32; 7] }` and `DaySummary::compute(apps: &[Application], now: i64, tz_offset_secs: i32, goal: u32) -> DaySummary`. `week[6]` is today, `week[0]` six days ago, counted by `submitted_at`. `waiting` counts `InStage(Submitted)` and `InStage(Waiting)`. Default goal is 17 (placeholder from the mockup; the user sets it later).
  - `DaySummary::ring_fraction(&self) -> f32`: `applied_today / goal` clamped to 0.0..=1.0, and `0.0` when `goal == 0`.
  - `fn truncate(s: &str, max_chars: usize) -> String`: counts `char`s, appends `…` when cut.
  - `struct Chip { pub label: &'static str, pub tone: Tone }`, `enum Tone { Neutral, Accent, Good, Bad }`, `fn chip_for(status: &Status) -> Chip` (`NeedsYou` is `("Needs you", Accent)`, Interview `Good`, Rejected `Bad`, the rest `Neutral` with `Stage::label`).
  - `struct JobRow { pub id: i64, pub title: String, pub company: String, pub match_pct: u8, pub chip: Chip }` and `struct PipelineVm { pub summary: DaySummary, pub rows: Vec<JobRow> }` with `PipelineVm::build(apps: &[Application], now: i64, tz_offset_secs: i32, goal: u32) -> PipelineVm` (titles and companies truncated to 28 and 24 characters).
  - `struct NeedsYouVm { pub first: Option<NeedsYouItem>, pub queued: u32 }`, `struct NeedsYouItem { pub app_id: i64, pub company: String, pub role: String, pub question: Question }`, `NeedsYouVm::build(apps: &[Application]) -> NeedsYouVm` (oldest by `updated_at` first; `queued` counts the rest).

- [ ] **Step 1: Write failing tests:**
  - `empty_summary_has_zero_ring_without_panic` (Review Focus 1): `compute(&[], 0, 0, 17)` has `applied_today == 0`, `ring_fraction() == 0.0`; with `goal == 0` also `0.0`.
  - `ring_clamps_above_goal`: 20 applied with goal 17 gives `1.0`.
  - `week_buckets_by_local_day`: submissions at `now`, `now - 86_400` and `now - 7 * 86_400` land in `week[6]`, `week[5]`, and not at all; a `tz_offset_secs` of `+25_200` moves a submission at 20:00 UTC into the next local day.
  - `truncate_handles_long_and_non_latin` (Review Focus 4): `truncate("PT Teknologi Nusantara Sejahtera Abadi", 10)` is 10 chars ending in `…`; a 5-character Japanese string with `max_chars = 3` is cut on char boundaries without panic; a string already short is unchanged.
  - `chip_labels_and_tones`.
  - `needs_you_vm_orders_oldest_first_and_counts_queue` (Review Focus 2): three `NeedsYou` apps give `first` as the oldest and `queued == 2`; none gives `first == None`.
  - `pipeline_vm_rows_follow_input_order`.
- [ ] **Step 2: Run** `cargo test -p ningyo-core summary view_model`. Expected: FAIL.
- [ ] **Step 3: Implement** both files.
- [ ] **Step 4: Run** the same command. Expected: pass. Then `cargo test -p ningyo-core` for the whole crate. Expected: pass.
- [ ] **Step 5: Commit** `feat: add summary and popover view-models`.

### Task 5: Hover tracker (pure logic) and app crate scaffold

**Files:**
- Create: `crates/app/Cargo.toml` (package name `ningyo-app`), `crates/app/src/main.rs` (stub), `crates/app/src/hover.rs`
- Modify: `Cargo.toml` (add `crates/app` to `members`)

**Interfaces:**
- Produces (`crates/app/src/hover.rs`):
  - `struct Zone { pub x0: f32, pub y0: f32, pub x1: f32, pub y1: f32 }` with `Zone::contains(&self, p: (f32, f32)) -> bool` (edges inclusive) and `Zone::union(&self, other: &Zone) -> Zone`.
  - `enum HoverAction { None, Open, Close }`.
  - `struct HoverTracker`; `HoverTracker::new(grace: Duration) -> HoverTracker`; `fn update(&mut self, now: Instant, pointer: (f32, f32), icon: &Zone, popover: Option<&Zone>) -> HoverAction`. Behaviour: when closed and the pointer is inside `icon`, return `Open` and treat as open. When open, inside `icon ∪ popover` resets the outside timer; outside for at least `grace` returns `Close` and treats as closed; otherwise `None`.
- App `Cargo.toml` depends on `ningyo-core`, `gpui` and `tray-icon` (pinned, see Global Constraints) and `core-graphics = "0.24"`.

- [ ] **Step 1: Write failing tests** in `hover.rs` using fixed base `Instant` plus `Duration`s:
  - `opens_when_pointer_enters_icon`; `none_when_pointer_far_away`.
  - `stays_open_inside_popover_below_icon`: pointer inside the popover zone but outside the icon returns `None` for 5 s.
  - `closes_only_after_grace`: outside for 399 ms returns `None`; at 400 ms returns `Close`.
  - `returning_inside_cancels_close`: outside 300 ms, back inside, outside again 300 ms returns `None`.
  - `edge_jitter_does_not_flap` (Review Focus 3): pointer alternating between `x1` and `x1 + 0.5` every 30 ms for 2 s produces at most one `Open` and zero `Close` when the popover zone covers the icon's lower edge, since the 400 ms grace absorbs it.
  - `negative_coordinates_work`: icon zone at `x0 = -1400` (monitor to the left) opens and closes correctly.
  - `reopens_after_close`.
- [ ] **Step 2: Run** `cargo test -p ningyo-app hover`. Expected: FAIL.
- [ ] **Step 3: Implement** `hover.rs`; `main.rs` can be `fn main() {}` for now.
- [ ] **Step 4: Run** the same command. Expected: pass.
- [ ] **Step 5: Commit** `feat: add hover tracker`.

### Task 6: Menu bar icon art and tray wiring

**Files:**
- Create: `crates/app/src/tray_icon_art.rs`, `crates/app/src/tray.rs`, `scripts/dev/approach_icon.py`, `scripts/dev/glide.py`
- Modify: `crates/app/src/main.rs`

**Interfaces:**
- Consumes: `IconState` (Task 2), `Zone` and `HoverTracker` (Task 5).
- Produces:
  - `tray_icon_art::render_icon(state: IconState, size_px: u32, frame: u32) -> Vec<u8>`: RGBA, `size_px * size_px * 4` bytes. Idle: plain outline of a paper plane in dark grey on transparent. Working: filled plane with an orange (`#ff9a3c`) ring whose arc start angle depends on `frame % 12`. NeedsYou(n): orange filled rounded square with dark plane and a red (`#e11d48`) badge dot in the top right (a digit is not drawn; n only decides badge presence). GoodNews: green (`#34d399`) filled rounded square.
  - `tray::build_tray(state: IconState) -> tray_icon::TrayIcon`, `tray::set_state(tray: &TrayIcon, state: IconState, frame: u32)`, `tray::icon_zone(rect: &tray_icon::Rect, scale: f32) -> Zone` (physical to points), and `tray::display_scale() -> f32` reading the real main-display scale factor (not a constant).

- [ ] **Step 1: Write failing tests** in `tray_icon_art.rs`:
  - `buffer_length_matches_size`: for all four states, `len == size * size * 4`.
  - `needs_you_has_orange_centre_and_badge`: centre pixel is `#ff9a3c` family (R 255, G within 20 of 154); a pixel in the top-right region is red-dominant.
  - `good_news_centre_is_green`.
  - `idle_corners_are_transparent`.
  - `working_frames_differ`: `render_icon(Working, 36, 0) != render_icon(Working, 36, 3)`.
- [ ] **Step 2: Run** `cargo test -p ningyo-app tray_icon_art`. Expected: FAIL.
- [ ] **Step 3: Implement** the art by plain per-pixel drawing (signed distance for circle and rounded square); `tray.rs` per the interfaces; `icon_zone` divides rect position and size by `scale`. Copy the two scripts from `spike/gpui-menubar/tools/` unchanged.
- [ ] **Step 4: Run** the same test command. Expected: pass.
- [ ] **Step 5: Verify on screen.** `cargo run -p ningyo-app` builds and a menu bar icon appears. Capture `screencapture -x -R0,0,1512,40 <scratch>/bar.png` and view it. Expected: an icon at the right of the notch. Stop the app afterwards (`pkill -f ningyo-app`).
- [ ] **Step 6: Commit** `feat: add menu bar icon art and tray wiring`.

### Task 7: Popover window with Pipeline tab and hover wiring

**Files:**
- Create: `crates/app/src/popover/mod.rs`, `crates/app/src/popover/theme.rs`, `crates/app/src/popover/pipeline.rs`
- Modify: `crates/app/src/main.rs`

**Interfaces:**
- Consumes: `PipelineVm`, `NeedsYouVm` (Task 4), `Store` and `open_or_reset` (Task 3), `HoverTracker` and `Zone` (Task 5), tray API (Task 6).
- Produces: `popover::PopoverView` (GPUI `Render`) holding `PipelineVm`, `NeedsYouVm`, the selected tab (`Pipeline | NeedsYou | Rules | Cvs | Profile`) and a `running: bool`; `popover::open(cx: &mut App, icon: &Zone) -> WindowHandle<PopoverView>` creating a borderless `WindowKind::PopUp`, `focus: false`, transparent window 720 px wide at `x = icon centre - 360` clamped to the screen, `y = icon bottom + 6`. `main.rs` runs the 30 ms loop from the spike: poll the global pointer (`core-graphics` `CGEvent` location), call `HoverTracker::update`, open or close the window, and refresh the view-models from the store each time it opens.
- Seed: when the store is empty and env `NINGYO_SEED=1`, insert `fixtures::sample_applications()` and set a few statuses so the data covers NeedsYou, Interview, Waiting and Rejected.

- [ ] **Step 1: Write failing view-level tests** in `crates/core/src/view_model.rs` are already covered by Task 4; here add `crates/app/src/popover/theme.rs` test `tone_colours_match_spec`: `Tone::Accent` maps to `0xff9a3c`, `Good` to `0x34d399`, `Bad` to `0xf87171`, `Neutral` to `0x26262b`.
- [ ] **Step 2: Run** `cargo test -p ningyo-app theme`. Expected: FAIL.
- [ ] **Step 3: Implement** `theme.rs`, then `pipeline.rs` and `mod.rs` to match the mockup: header tabs and the "Pip is running" switch (toggle calls `Store::set_running`), left column (progress ring from `ring_fraction`, seven week bars with today in orange, waiting, interview and rejected counts), right column ("live now" card for the first row in Found..Tailoring with the five-step tracker, then the job list with chip, match percent and relative time). Empty store shows an empty-state message and an empty ring (Review Focus 1). Rows truncate long names via the view-model.
- [ ] **Step 4: Run** `cargo test -p ningyo-app theme`. Expected: pass.
- [ ] **Step 5: Verify hover end to end** (same method as the spike): `NINGYO_SEED=1 cargo run -p ningyo-app &`; `python3 -I scripts/dev/approach_icon.py <icon_x_pt> 14`; `screencapture -x -R0,0,1512,420 <scratch>/pop.png` and view it. Expected: the 720 px black popover under the icon with the seeded pipeline. Then `python3 -I scripts/dev/glide.py <icon_x> 14 <icon_x> 110` and confirm it stays open; then glide away and confirm it closes (log line `closed`). Icon x comes from the `Enter` event rect divided by scale.
- [ ] **Step 6: Commit** `feat: add hover popover with pipeline tab`.

### Task 8: Needs-you banner and inline answer

**Files:**
- Create: `crates/app/src/popover/needs_you.rs`
- Modify: `crates/app/src/popover/mod.rs`, `crates/app/src/main.rs`

**Interfaces:**
- Consumes: `NeedsYouVm`, `Store::save_answer`, `Store::set_status`, `Status::answered` (Tasks 1, 3, 4), tray `set_state` (Task 6).
- Produces:
  - `needs_you::submit_answer(store: &Store, item: &NeedsYouItem, value: &str, now: i64) -> Result<(), AnswerError>`: trims `value`, returns `Err(AnswerError::Empty)` for an empty result, otherwise saves it under `item.question.key` and sets the application to `status.answered()`.
  - `needs_you::skip(store: &Store, item: &NeedsYouItem, now: i64) -> Result<(), StoreError>`: sets the application to `InStage(Skipped)` (a stage the user chose; `Rejected` is reserved for a company decision).
  - `enum AnswerError { Empty, Store(StoreError) }`.
- The slim one-line banner at the top of the Pipeline tab shows company, role and question, an inline field, Send and Skip (see mockup); `queued` shows as "+N more".

- [ ] **Step 1: Write failing tests** (in `needs_you.rs`, using `Store::open_in_memory`):
  - `submit_answer_saves_and_resumes`: an app `NeedsYou { resume_at: Tailoring, question key "salary" }`; after `submit_answer(.., "18.000.000", now)` the app is `InStage(Tailoring)` and `answer("salary") == Some("18.000.000")`.
  - `empty_answer_is_rejected_and_state_unchanged`: whitespace-only input returns `Err(AnswerError::Empty)` and the app is still `NeedsYou`.
  - `answer_is_trimmed`.
  - `skip_marks_skipped`: status `InStage(Skipped)`.
  - `queue_drains_in_order`: with two `NeedsYou` apps, answering the first makes `NeedsYouVm::build` return the second as `first` and `queued == 0`; `icon_state` goes from `NeedsYou(2)` to `NeedsYou(1)` to `Working`.
- [ ] **Step 2: Run** `cargo test -p ningyo-app needs_you`. Expected: FAIL.
- [ ] **Step 3: Implement** `submit_answer`, `skip`, and the banner UI. **Known risk, resolve first:** a `focus: false` popup may not receive keystrokes. Spike: in the banner, on click of the field call the window's activate function so it becomes key and receives `on_key_down`; handle characters, backspace and Return. If activation closes the popover (because the pointer polling or focus change), keep the popover open while the field has focus (add an `editing` flag the hover loop respects). If neither works, fall back to opening a small separate focused window for the answer and record the finding in the spec's spike notes.
- [ ] **Step 4: Run** the unit tests again. Expected: pass.
- [ ] **Step 5: Verify by hand.** Seed, hover, type `18000000` into the field, press Return. Expected: the banner moves to the next question or disappears, the job row chip changes from "Needs you", and the menu bar icon changes from orange to the working ring (or idle) within one poll.
- [ ] **Step 6: Commit** `feat: answer needs-you questions inline`.

### Task 9: Launch hygiene and release build check

**Files:**
- Modify: `crates/app/src/main.rs`, `crates/app/src/tray.rs`
- Create: `README.md` (short run instructions) at repo root if none exists

**Interfaces:** none new.

- [ ] **Step 1: Write failing test** in `crates/core/src/store.rs`: `open_or_reset_creates_parent_dir` (path in a not-yet-existing nested temp directory).
- [ ] **Step 2: Run** `cargo test -p ningyo-core store`. Expected: FAIL.
- [ ] **Step 3: Implement** parent-directory creation in `open_or_reset`; in `main.rs` use `~/Library/Application Support/ningyo/ningyo.sqlite3`; refuse to start a second instance (an advisory lock file next to the database, exit with a log line); read `tray::display_scale()` once per open instead of any constant.
- [ ] **Step 4: Run** `cargo test --workspace`. Expected: all pass. Then `cargo build --release -p ningyo-app`. Expected: success.
- [ ] **Step 5: Measure.** Run the release binary for 60 s with the popover closed and open; record `ps -o rss,%cpu` for both in `docs/superpowers/specs/2026-11-12-job-agent-design.md` under the stack spike notes. Expected: idle CPU clearly lower than the spike's 10 percent debug figure. If it is not, lengthen the poll interval while closed (poll only after a tray `Enter` plus 3 s, otherwise stay at 100 ms).
- [ ] **Step 6: Commit** `feat: harden launch and record release metrics`.

---

## Self-review

- **Spec coverage:** menu bar item and icon states (Tasks 2, 6), hover for detail (Tasks 5, 7), popover tabs and Pipeline content (Task 7), slim needs-you banner with inline answer and saved answers (Tasks 3, 8), "Pip is running" switch (Tasks 3, 7), local SQLite and recovery (Tasks 3, 9), spike-derived constraints (Global Constraints, Tasks 5 to 7, 9). Not here by design: rules, profile, CVs, discovery, Send, Gmail (plans 2 to 4), and the daily cap enforcement (needs the agent). The good-news green icon and the flash after a submission are covered by icon state only; the brief "submitted" flash is deferred to plan 4 with Send.
- **Placeholders to settle in later plans:** daily goal 17 and the Pip artwork are placeholders from the mockup.
- **Known gaps I could not close here:** keyboard input in a non-key GPUI popup (Task 8 has the fallback), real-mouse behaviour (the spike used synthetic events), second monitor, auto-hidden menu bar and full-screen apps; Task 7 Step 5 and Task 8 Step 5 are the first real checks.

---

## Follow-ups after plan 1 (from the review ledger; nothing here blocks plan 1)

**For plan 2 (profile, CV, agent writes rows):**
- [x] One undecodable status row makes `Store::list()` fail for every row (`store.rs`); make `list` skip-and-log bad rows.
- [x] Cover all `model.rs` stage transitions, including terminal stages and `ask`/`with_outcome` from `NeedsYou`, and both error variants with inline unit tests.
- [x] Cover `icon_state` precedence pairs (NeedsYou, GoodNews, Working, Idle), every Idle and Working stage, acknowledged rows and the paused override with inline unit tests.
- Store read errors show "Pip is paused" in the popover (`snapshot.rs`); show an error state instead.
- `Store::acknowledge` is never called, so an Interview keeps the icon green forever; decide what acknowledges good news (plan 4, Gmail status).

**For the Needs-you tab plan:**
- Draft answers are lost when the popover closes; keep the draft in `Shell` keyed by application id. Also: a still-focused field is not re-armed after the 60 s idle release; no paste or IME input; caret hidden when the draft overflows the 170 px field; no draft length cap; "+N more" and role text clip on long company names; job rows clip without "…".
- Needs-you ordering tie on equal `updated_at` should break by id; `set_snapshot` compares `app_id` only, so a re-asked question keeps the old draft.
- `type_text.py`: non-ASCII digit raises a traceback. `click_at.py` trusts the caller's `--within` rectangle; before the next scripted session, check the window owner under the point (`CGWindowListCopyWindowInfo`).

**Platform and packaging (before anyone else installs this):**
- Main display only: the tray rect uses the icon window's scale and the popover is clamped to the main display (`tray.rs`, `popover/mod.rs` `zone_for`). Documented in the README.
- The icon can be hidden behind the notch on a crowded menu bar; no fallback yet (a global hotkey or a Dock/app-window entry would give one).
- No Quit item; GPUI uses the Regular activation policy so a Dock icon likely appears (read from source, not seen).
- Corruption warnings go to stderr only; a Finder-launched app has no log sink.
- DB file is created before it is chmodded 0600 (umask window outside the default 0700 directory); pre-create with `OpenOptions::mode(0o600)`.
- Dev switches (`NINGYO_ICON_STATE`, `NINGYO_AUTO_OPEN`, `NINGYO_SEED`, `NINGYO_DB`) live in production paths; gate them behind a debug feature later.
- Idle loop wakes every 100 ms for states that do not animate (`main.rs`); tick only while Working or NeedsYou.
- Minor: `NINGYO_SEED` with a non-`1` value logs a misleading "ignored" line when an override is set; `needs_pointer`, `tighten = source == Default` and the `seed_allowed` wiring in `open_store` are not covered by a test.
- Core test coverage against the 80 percent target was not measured (no coverage tool installed).
