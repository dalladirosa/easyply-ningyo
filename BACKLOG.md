# Backlog

The single source for what Career Island is for, what is being built, and what is done.
Update it in the same PR as the work: move an item to **In progress** when work starts and to
**Done** (with its PR) when it merges. Keep one item in progress at a time.

The design notes in `docs/superpowers/` (specs and plans) are background: the plans' checkboxes
were never kept up to date and describe the earlier local-only Rust design.

## Goal

A macOS menu bar app with an AI agent that does the job-hunting legwork, entirely on your Mac:

- finds jobs that match **your** rules (roles, location, remote, salary, companies to skip);
- tailors a CV for each job from your profile, and **never invents** experience: anything the
  profile doesn't support is shown as a gap, not written;
- asks only when it must (a missing fact, the final send); you tap **Send** for every job;
- tracks replies from Gmail (interview, rejection, offer) and shows progress at a glance.

Decided: local only; Go server (`server/`) with Postgres in Docker, kept running by a launch
agent; the Rust app (`crates/app`) talks to it over HTTP and an event stream; models come from
Agent Settings (Claude and ChatGPT plans through their CLIs, Command Code, any
OpenAI-compatible endpoint), several connected at once.

## Plan

1. **Foundation.** Menu bar app, tracker, Career Memory, Job Hunter, Agent Settings, local server. *Done.*
2. **Use your own models.** Subscription providers, several at once. *Done.*
3. **The core promise.** A tailored CV per job, checked against your facts, as a PDF you review. *Done.*
4. **Trust the inputs.** Review what a CV import extracts; CI on every PR; Gmail working in the installed server. *In review (#27, #24, #25).*
5. **Learn from you.** Feedback memory: the agent learns from your skips and edits, and you approve each note. *In review (#28).*
6. **Assisted apply.** Fill application forms in a separate browser with per-ATS playbooks (skills) and tools, behind approval gates.

## In progress

Each item is one PR; they were branched together from `career-island`, so whichever merges
second may need a rebase. #27 and #28 both add migration `00012`: renumber the later one.

- [ ] **Review step for CV import** — [PR #27](https://github.com/dalladirosa/easyply-ningyo/pull/27).
  Extraction stops at a review list (grouped by section, bullets under their role); duplicates
  and deleted facts start rejected; Apply sends each decision, then applies only accepted ones.
- [ ] **CI on `career-island`** — [PR #24](https://github.com/dalladirosa/easyply-ningyo/pull/24).
  Linux job: gofmt, vet, Go tests with a Postgres service, the contract suite. macOS job:
  `cargo check` and `cargo test`.
- [ ] **Gmail in the installed server** — [PR #25](https://github.com/dalladirosa/easyply-ningyo/pull/25).
  The installed server reads the Google OAuth client from the login Keychain
  (`career-server google-client set`). Still needs your Google Cloud OAuth client (README,
  "Connecting Gmail").
- [ ] **Feedback memory** — [PR #28](https://github.com/dalladirosa/easyply-ningyo/pull/28).
  Skip reasons, edited answers, replies and manual stage moves become signals; a distil task
  proposes notes you approve in Career Memory; approved notes reach scoring and drafting,
  never the CV check.
- [ ] **Survive a reboot** — [PR #26](https://github.com/dalladirosa/easyply-ningyo/pull/26).
  The server waits for Postgres with backoff instead of crash-looping, `/health` reports the
  database, and the install script warns when Docker or OrbStack won't start at login. The real
  reboot test is still yours (checklist in the PR).
- [ ] **Finish the code review** — [PR #29](https://github.com/dalladirosa/easyply-ningyo/pull/29).
  No per-user scoping gaps found; seven defects fixed (score cap, visa preference ignored, null
  policy 500, foreign document ids in imports, oversize inputs, tombstone key on re-create,
  deleted facts in form answers).

## Todo

Nothing queued; pick the next item from Later.

Later:

- [ ] Assisted apply: per-ATS skills, browser tools, approval gates (plan step 6).
- [ ] Answer a CV gap in place (I have it / not true / skip), as the Rust engine's UI did; today a
  `told` or `not_true` fact added in Career Memory closes the gap on the next view.
- [ ] Attach the tailored CV to the form's `resume` field instead of asking for it.
- [ ] Planning loop for multi-step goals ("find 5 fintech roles, research, tailor, queue them").
- [ ] `Memory.md` view of Career Memory you can read, edit and load back.
- [ ] Usage guard for ChatGPT (Codex reports no usage today).
- [ ] Model picker closes on a click outside it.
- [ ] Speak button on Career Memory (voice input; the button does nothing yet).
- [ ] Drop the old `career` database (Rust-era test data) once nothing needs it.

## Known gaps

- Real Gmail OAuth has only been tested against fake servers.
- Codex sends about 25–35k input tokens per call, so it uses a ChatGPT plan much faster than
  Claude uses its plan for the same work.
- Running the subscription CLIs headlessly for background work uses the user's own login; whether
  the providers allow this much automated use isn't confirmed.
- The tailored CV has only run against the fixture model; no real model has tailored one yet.
- No real reboot has been tested yet. This Mac runs OrbStack with `app.start_at_login` off, so
  Postgres won't come back after a reboot until that's turned on
  (`orbctl config set app.start_at_login true`).
- Feedback memory has only run against the fixture model.

## Done

| What | PR |
|---|---|
| CI workflow for tests and lint (on the old `dalladirosa/ningyo` branch only) | #9 |
| Salary minimum outside Indonesia; remote/relocation jobs first | #10 |
| Recheck recorded jobs when filters are saved | #11 |
| CV import and per-job CV tailoring, local Rust engine (not wired into the current server) | #12 |
| Menu bar hover card | #15 |
| WorkCat tracker window | #16 |
| Quick Log; legacy dashboard retired | #17 |
| Career Memory page and shared sidebar | #18 |
| Job Hunter, Agent Settings and Watchlist | #19 |
| WorkCat menu bar icon with light/dark palettes | #20 |
| Go server replaces the Rust server; Career Memory backed by it; launch agent, Keychain key and token bootstrap; OpenAPI contract and black-box suite; PDFKit text helper | #21 |
| Claude and ChatGPT subscriptions as model providers: locked-down `claude -p` / `codex exec` runs, usage pause above 80% of a Claude window, several providers at once, floating model picker | #22 |
| Tailored CV per job: Go port of the never-invent engine inside Prepare, `cv.pdf`, CV card in Review & Apply and on Tailor CV | #23 |
