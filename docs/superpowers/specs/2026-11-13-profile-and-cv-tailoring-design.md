# Profile and CV tailoring (plan 2 of 4): design

Status: draft for approval, nothing built. Extends `2026-11-12-job-agent-design.md` (read it first; this document only adds to it). Plan 1 (menu bar app, popover) is built; this is the next piece.

## Intent

The user has one English CV (a PDF) and a LinkedIn profile, and nothing else written down. They want the agent to turn those into a profile it can use, and to write a tailored CV for each job from that profile, without ever inventing experience. Plan 2 builds that: importing the CV and LinkedIn, the profile, tailoring from a pasted job post, and exporting a PDF. Finding jobs, the user's rules, sending applications and reading Gmail stay in plans 3 and 4.

## Goals

- Import the CV PDF and the LinkedIn profile (PDF export or pasted text) into a profile the user can read and correct.
- For a pasted job post: list what the job asks for, mark which items the profile covers, show gaps, and produce a tailored CV with changed lines highlighted.
- Export the tailored CV as a clean PDF in the app's own template, in English.
- Let the user answer a gap ("do you have Looker?"); the answer becomes a saved fact so it is never asked twice.
- Use the user's Command Code subscription as the model provider, with the provider and model swappable.

## Non-goals

- No cover letters, no Bahasa Indonesia, no keeping the user's original CV layout (all later, if ever).
- No scraping of LinkedIn. No finding jobs, no rules, no Send, no Gmail (plans 3 and 4).
- No automatic tailoring yet: the first version tailors when the user pastes a job post.
- No multi-user, no sync, no cloud storage of the profile.

## Anti-goals (a failure even if it technically works)

- **Invented experience.** A tailored CV may reorder, reword and emphasise profile facts. It never adds a skill, tool, job, number or claim that is not a fact in the profile. A missing requirement is shown as a gap, not filled.
- Sending the user's CV to a service they did not choose, or logging CV contents anywhere.
- A tailored PDF that job sites cannot read (an image, or text in a layout that scrambles when parsed).
- Losing the user's corrections: re-importing a CV must not silently overwrite facts the user edited or answered.

## What the user decided

- **Inputs.** One English CV as a PDF and the LinkedIn profile (PDF export or pasted text). Nothing else exists. Unwritten facts are collected through "needs you" questions and saved as the user's own answers.
- **Tailoring.** From the profile only, with a second check that flags and removes unsupported lines. Output is a PDF in the app's own template, English only. No cover letters. First version: paste a job post, get a tailored CV.
- **Model access.** Command Code's Provider API (OpenAI-compatible, `https://api.commandcode.ai/provider/v1`) with the user's own key, held in the macOS Keychain. If `~/.commandcode/auth.json` exists the app asks permission before using the key in it; otherwise the user pastes a key once. The user has used this subscription from Pi without trouble, so their plan is assumed to include Provider API access. Provider, address, model and key are settings so another provider can replace it.
- **Default model: GLM 5.3 Flash** (user's choice). Builder confirms its exact model id from the provider's model list, then checks with the real key (within the call cap) whether it reads PDFs; if not, the local text-extraction path is the default for it. It must still pass the "never invent" checks; if it fails them clearly, report to the user rather than switching models silently. It stays a setting.
- **Where the work happens.** A normal app window, the **Pip window**, with a side menu: Profile, CVs, Connection. Mockup: `docs/superpowers/specs/assets/2026-11-13-pip-window-mockup.html` (made-up content).
- **Popover change.** The popover tabs become **Overview, Jobs, Needs you, Settings**. Rules, CVs and Profile leave the popover (they live in the window; Rules arrives with plan 3). The Settings tab holds: the hotkey on or off, the daily goal (a stepper, default 17), a connection status line with "Change…", an **Open Pip window** button (opens on Profile) and **Advanced settings…** (opens on Connection). When no model is connected the Settings icon carries the orange attention dot, the connection row says so, and **Connect…** opens Connection. Mockup: `docs/superpowers/specs/assets/2026-11-13-popover-settings-tab-mockup.html`. The "Pip is running" switch stays in the header.

- **Real model and real CV may be used while building and testing.** The user said so explicitly. Rules that come with it:
  - The key is read only from `~/.commandcode/auth.json` or the `COMMAND_CODE_API_KEY` setting, by the program itself. It is never printed, logged, committed, or pasted into a prompt, a report or a message (including prompts to helper agents).
  - The CV is a file the user points to, kept outside the repository and never committed. No report, log or message quotes its text; reports may say only "read OK", counts, and which checks passed.
  - The CV leaves the machine only to the connected provider (Command Code), which the user accepts for these tests.
  - The real model is used to choose the default model (does it read PDFs, does it follow the "never invent" rule, what does one tailoring cost) and for a final end-to-end run. Everything else uses the fake provider.
  - Spending is capped: at most 40 real model calls across the whole build. At 30 the builder reports the count and cost so far; going past 40 needs the user's approval.
  - The user still does their own final check (connect, import, paste a job post) before the plan is considered done.

## My calls (the user did not decide these; the builder may overrule with a reason)

- **Reading the PDFs.** Send the PDF to a PDF-capable model so the model reads the layout. If the chosen model cannot read PDFs, extract the text locally and send that. The Connection page's "Test connection" reports whether the model can read PDFs (a small probe).
- **Profile as facts.** The profile is a list of facts grouped into sections (summary, roles with bullets, skills, education, and "things you told Pip"). Every fact has an id and a source: CV, LinkedIn, or the user's answer. A user edit or an answer is marked user-owned and survives re-import.
- **Enforcing "never invent".** The tailor produces a structured CV in which every line lists the fact ids it comes from. A deterministic check rejects any line with no fact id, an unknown id, or numbers or named tools that do not appear in the cited facts. Then a second model pass flags anything still unsupported. Flagged lines are removed and shown to the user, not silently kept. Known limit: a lowercase tool name that is neither a profile skill nor a word of the job's requirements passes the deterministic check; the model verifier is the backstop. Known limit: a CV whose Experience has no role lines keeps its bullets, since there is nothing to place them under.
  - A "Yes" gap answer stores only the user's words as citable text; the requirement it answers is kept apart and used only to not ask again (R29). In Experience, a bullet line must come after a line of its own role with no other role line between, else it is removed as "listed under the wrong job" (R34).
- **Highlights.** "Changed lines" are computed by comparing the tailored CV to the profile's own order and wording, not by asking the model what it changed.
- **Output PDF.** Single column, real selectable text, standard headings, nothing in images or tables, so applicant tracking systems can read it. The library is the builder's choice.
- **Model calls.** OpenAI-style chat completions with structured (JSON) output. Timeouts, one retry, errors shown in the UI in plain words. The key is never logged and CV text is never logged.
- **First import consent.** Before the first import the app says plainly that the CV is sent to the connected provider.
- **Second window.** The Pip window is a normal GPUI window that takes focus and can open a native file picker. Whether GPUI 0.2.2 supports a second window and a file picker next to the popover is untested: **spike this first**.
- **Spike result (Task 1).** Ruling: **GPUI window + GPUI panels** (`spike/pip-window/`). Evidence: next to a live `WindowKind::PopUp`, `cx.open_window` (Normal, 860 × 560) with `cx.activate(true)` + `activate_window()` became the front app and received a key posted to its pid (`pip key: a`), and `cx.prompt_for_paths` and `cx.prompt_for_new_path` each showed the native panel. Other findings: GPUI opens both panels with `beginWithCompletionHandler` and no parent window, so they are free-floating, not sheets, not modal to the Pip window, can be open at the same time and stay on screen after the Pip window closes (Tasks 13 to 15 should disable the buttons while a panel is open and not assume the window owns it); removing the Pip window does not quit the app and the popover stays; the unbundled spike shows a Dock icon from launch, before the Pip window opens. Unverified: the cancel result (the panel UI runs in Apple's `openAndSavePanelService` XPC process, so an Escape posted to the app's pid does not reach it), and hover open and close of the popover while the window exists.
- **Settings tab icon.** The sliders icon (the one Rules used).
- **Storage.** Local SQLite, same database, new tables for facts, imported sources, tailored CVs and settings; the hotkey flag and daily goal live in settings. The daily goal setting replaces the hard-coded `DEFAULT_GOAL = 17` in the summary.

### More calls, settled after a builder review (mine, overrule with a reason)

- **A pasted job post is a standalone "tailoring" record**, not an `applications` row. It stores the pasted text, the company and role (extracted by the model, editable), the extracted requirements and the tailored CV. It does not appear in Jobs or Overview and does not change the daily counts. Plan 3 will link real jobs to these records. Gap questions are answered **inside the Pip window** (CVs page); in plan 2 they are not queued in the popover's Needs you tab.
- **A gap answer is a fact in the user's own words.** Quick choices: "Yes, add a line" (requires one line of detail, which becomes a user-owned fact the tailor may use), "No" (stored as a negative fact: never include it and never ask again), "Skip". Answering "Yes" re-runs the tailor for that record (one model call). Plan 1's `answers` table stays for questions such as the salary; the "Things you told Pip" list shows both it and the answer facts.
- **Text input in the Pip window is a small hand-built widget**, like the answer field in plan 1 but extended: multi-line for the job-post and LinkedIn paste boxes, paste (Cmd-V), typing, backspace, left and right arrows, Home and End; no mouse selection, no undo. Editing a fact is a modal edit of that one fact with the same widget. `gpui-component` is not used (part of it is GPL v3). If a better field is needed later, that is a later plan.
- **If the second-window and file-picker spike fails,** fall back in this order: call the native macOS open panel directly; if a second window itself fails, show the Pip pages inside an enlarged popover opened by the same buttons. The controller of the build decides at the spike and records it as a ruling.
- **Re-import.** Facts are matched within their section by normalised text (case, whitespace and punctuation ignored). Facts the user edited, answered or deleted are kept: deletions are remembered so they do not reappear. When the CV and LinkedIn disagree about the same role (title or dates), both are kept and flagged "differs", and an import review step lists what was added, changed and in conflict before anything is saved.
- **Contact details** (name, email, phone, city, links) are a "Contact" section of identity facts, extracted and editable like the rest. The tailored CV header always includes them, and the changed-lines highlight ignores them.
- **Tests.** Automated tests use a fake provider so they are fast, free and repeatable. The real provider is used for the measured checks listed under "What the user decided".
- **`auth.json` format.** The builder reads the field names from the open-source pi-commandcode-provider code (https://github.com/patlux/pi-commandcode-provider). If that is not enough, the user is asked to run one command that prints only the file's key names, never the key.

## Constraints and risks

- Rust and GPUI 0.2.2, pinned, as in plan 1. New dependencies need a reason (HTTP client, Keychain, PDF output); pin them.
- macOS 14 or later. Files stay under 400 lines. Immutable data patterns. No secrets in the repo.
- The CV and LinkedIn data are personal: local SQLite only (mode 0600 in a 0700 directory, as in plan 1); only the connected provider receives them, and only when the user triggers an import or a tailoring.
- Job posts are text from strangers and are untrusted input to the model: the model gets no tools, only text in and structured text out, and its output is validated before use.
- Command Code's plan terms and per-model prices are unverified; a 403 from the API (no Provider API access) must show a clear message, not a crash.
- Which Command Code models read PDFs and follow the "never invent" rule well is unknown; the model is a setting and the default needs a measured choice.

## Left to the builder

Crate choices (HTTP, Keychain, PDF output, local PDF text extraction), prompts and JSON schemas, retry and timeout values, the database schema, the exact layout inside the mockups, error wording, and the test strategy (including a fake provider for tests).

## Open

- The cost per tailored CV with GLM 5.3 Flash, and whether it reads PDFs (measured with the user's key and CV, inside the call cap above).
- Where the user's CV file is on disk (the user tells the builder the path when testing starts).
- The wording and timing of the first-import consent.
- Whether the daily goal stepper needs limits (a sensible default would be 1 to 100).
