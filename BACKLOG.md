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
3. **The core promise.** A tailored CV per job, checked against your facts, as a PDF you review.
4. **Trust the inputs.** Review what a CV import extracts; CI on every PR; Gmail working in the installed server.
5. **Learn from you.** Feedback memory: the agent learns from your skips and edits, and you approve each note.
6. **Assisted apply.** Fill application forms in a separate browser with per-ATS playbooks (skills) and tools, behind approval gates.

## In progress

- [ ] **Tailored CV per job** — [PR #23](https://github.com/dalladirosa/easyply-ningyo/pull/23), in review.
  Prepare tailors a CV in Go (`server/internal/tailor`, ported from the Rust engine with its
  tests, which is deleted): one tailor call, the never-invent check, one verifier call, stored in
  `packages.cv` (or why it failed in `cv_error`). The application detail rechecks it against the
  profile as it is now; `GET /v1/applications/{id}/cv.pdf` renders it with DM Sans embedded.
  Review & Apply and the Tailor CV page show it: reworded and moved lines marked, gaps listed,
  removed lines with why, Download PDF to ~/Downloads.

## Todo

In priority order.

1. **Review step for CV import.** Everything extracted is applied at once today. Show candidates
   to accept or reject before applying (the server already supports per-candidate decisions).
2. **CI on `career-island`.** None runs today (the workflow from #9 went to the old
   `dalladirosa/ningyo` branch). GitHub Actions with a Postgres service: Go vet and tests, the
   contract suite, `cargo check` and app tests.
3. **Gmail in the installed server.** `scripts/install-local.sh` passes no
   `GOOGLE_CLIENT_ID`/`GOOGLE_CLIENT_SECRET`, so connecting Gmail fails. Needs a Google Cloud
   OAuth client; keep the secret in the Keychain, not the launch agent plist.
4. **Feedback memory.** Learn from skip reasons, edits to drafted answers and replies; distil
   short preference notes you approve; feed them into scoring and drafting.
5. **Survive a reboot.** Confirm Docker Desktop opens at login and the launch agent recovers
   once Postgres answers; test with a real reboot.
6. **Finish the code review.** Read line by line the Go packages that only had a `user_id`
   scan: `jobs` list and routes, `snapshot`, `evaluate`, profile facts/imports/preferences,
   `approvals/answers.go`.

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
