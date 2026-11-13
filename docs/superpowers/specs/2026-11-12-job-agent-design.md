# Job Agent: design

Working name: **Pip** (the mascot). Repo: `ningyo`. Status: draft for approval, nothing built.

## Intent

The user is job hunting and loses track of applications. They want an AI agent that does the legwork: it finds jobs, writes a tailored CV for each, and tells them what is happening, so they can see progress without opening a browser or a spreadsheet. Their words: "I can see the progress of my apply job, the job apply is done by the AI, I don't need to do anything" and "notify me if you need confirmation, or there's an update, and I can check the status".

Why a native Mac app: they want to see everything directly on their Mac, not in a web page. They already run Oyenza Studio (a "living notch" app, https://github.com/lucacadalora/oyenza-studio), which is the style reference: hover to expand, lively, small when idle. Oyenza owns the notch, so this app must not.

## Goals

- Show the progress of every application at a glance, and in detail on hover.
- Find jobs that match the user's own **rules** (role, location, remote or onsite, minimum salary, companies to skip). The user sets the rules. The agent does not decide what is "a good fit" by itself.
- Tailor the CV per job from the user's profile (CV plus experience and background details).
- Ask the user only when it must: missing information (for example expected salary) or the final send.
- Notify the user of updates (interview invite, rejection) and let them check status any time.

## Non-goals

- No web dashboard. No browser needed to use the app.
- No use of the notch or a Dynamic Island.
- No fully automatic submission in v1 (see "One tap" below). A per-source auto-submit switch may come later.
- No mobile app, no multi-user, no accounts.
- The agent does not judge job quality beyond the user's rules.

## Anti-goals (a failure even if it technically works)

- **Invented experience.** The agent may reorder, reword and emphasise what is in the profile. It never adds skills, jobs, numbers or claims that are not there. A requirement missing from the profile (for example a tool) is left out and shown to the user as a gap.
- **Anything sent without the user's tap** on that job (or an explicit "send all" for a visible batch).
- Spamming: a daily cap on applications (the mockup shows "12 of 17 daily goal"; the cap is user-set).
- Leaking the CV or profile outside the services needed to do the job.

## What the user decided

**Surface.** A menu bar item on the right side of the macOS menu bar, among the other status icons. The icon itself is the minimal notification. Hover opens the detail (a popover). Detail only on hover.

**Hotkey fallback (added after plan 1).** The menu bar icon can be hidden behind the notch on a crowded bar, so Control+Option+P also opens the popover (toggle). A hotkey-opened popover stays for 6 seconds unless the pointer enters it, then the normal hover rules close it. Registered through the `global-hotkey` crate; not yet configurable.

**Icon states.** Idle (plain outline), working (spinning orange ring), needs you (filled orange, pulsing, red count badge), good news (green, for example an interview invite). A submit confirmation flashes briefly and fades.

**Popover (as built after plan 1).** 600 × 252 points, black window with the system's own rounded corners and rim, one warm orange accent, DM Sans (bundled, SIL OFL 1.1), a mascot. The header is a row of **icon tabs**: Overview, Jobs, Needs you, Rules, CVs, Profile. Only the open tab shows its name (the others show an icon, and a name tooltip that is not yet verified with a real mouse). A "Pip is running" switch pauses the agent. Switching tabs is animated: the content fades and slides in, and the grey highlight slides to the new tab while the tabs change width.
- **Overview:** today's progress ring ("2 of 17"), week chart and waiting/interview/rejected counts on the left; the live job with its five-step tracker (Found, Matched, Tailoring, Review, Submit) on the right.
- **Jobs:** the job list with status chips (shows about three rows, then scrolls).
- **Needs you:** the oldest open question with the company and role, a wide answer field, Send and Skip, and "+N more" when others wait. The popover opens on this tab when a question is waiting, and the tab shows an orange attention dot. The earlier design had a one-line banner at the top of the Pipeline tab; the user moved it into its own section.
- CVs tab: for one job, what the job asks for, which items are in the profile, and a preview of the tailored CV with changed lines highlighted. A line states that nothing was invented.
- Answers the user types for "needs you" questions are saved to the profile so the agent never asks twice.

**Sources.** LinkedIn listings and company career pages (both named by the user). Indonesian boards (Glints, JobStreet, Kalibrr) are plausible additions; the user is in Indonesia (salary in Rp) and has not chosen them.

**One tap, for every job.** The agent prepares everything. The user sees "Ready" and taps **Send** per job (or **Send all** for a batch). The user chose this over full automation because it is safer and easier. Reason: LinkedIn's help centre says automated activity violates its User Agreement and sources report account restrictions.

**After sending (user accepted my proposal).** The user connects Gmail. The app reads only job-related replies (interview invites, rejections, requests for information) and moves the job's status from them. The app also needs to know a job was actually sent: for jobs where the user finishes the send in their own browser, the app asks or detects this and records it.

**Company career pages (user accepted my proposal).** The user keeps a watch list of companies in the Rules tab. The agent checks each company's job board on a schedule and applies the same rules. Without a list, only aggregator results are seen.

**CV and cover letter (user accepted my proposal).** The user uploads their CV as a document. The app keeps it as structured text (sections, roles, bullets) so a tailored version can be compared line by line. Output is a PDF in a clean template of the app's own, in English or Bahasa Indonesia to match the job. Cover letters are out of v1. Keeping the user's exact original layout is out of v1.

**Stack (user decided, after a spike): Rust with GPUI.** The user asked for Rust and GPUI over my first suggestion (Swift). A throwaway spike in `spike/gpui-menubar/` (not product code) showed on the user's Mac (macOS 26, no Xcode installed):
- `gpui` 0.2.2 with its `runtime_shaders` feature builds without Xcode; `tray-icon` 0.26.1 supplies the menu bar icon. Upstream GPUI has no menu bar API, so the two are combined.
- Hover works: `TrayIconEvent::Enter` opens a borderless `WindowKind::PopUp` window under the icon. An animation (`with_animation`) ran.
- GPUI never reports the pointer leaving that popup, because it is not the key window. The spike closes it by polling the global pointer position every 30 ms (`core-graphics`) against the icon plus popover rectangle, 400 ms grace. This worked but is a workaround; measured about 10 percent CPU in a debug build, release not measured.
- The tray rect is in physical pixels; the spike hard-coded Retina scale 2. A real build must read the display scale.
- Release build measured 2026-11-12 (`cargo build --release`, seeded data, 6 samples of `ps` over about 55 s, no pointer input): popover closed averaged 3.5 percent CPU (2.5 to 5.0) and 38 MB RSS; popover held open (`NINGYO_AUTO_OPEN=1`) averaged 4.6 percent CPU (3.4 to 6.2) and 54 MB RSS. Both are well below the spike's debug figure of about 10 percent, so the 30 ms poll stays. `ps` `%CPU` on macOS is a smoothed figure, so treat these as approximate.
- Not tested: real (non-synthetic) mouse, second monitor, auto-hidden menu bar, full-screen apps, text input in GPUI.
- Text input in the pop-up (Task 8 spike, 2026-11-12): GPUI 0.2.2 makes a `PopUp` an `NSPanel` with `NonactivatingPanel`, and `canBecomeKeyWindow` returns YES. Calling `window.activate_window()` on a click in the field makes the panel key without activating the app: the user's frontmost app stayed frontmost. Keys then reach `on_key_down` on a `track_focus`ed element (Return comes as `key == "enter"`). `cx.activate(true)` was not needed, and neither was a separate window. While the field has focus, the pointer-polling loop does not close the popover (an `editing` flag). The flag clears on Send, Skip, Escape, a click outside the field, and when the window resigns key. Tested with synthetic events: the clicks went through the HID event tap (`CGEventPost`), and the keys were posted to the app's pid (`CGEventPostToPid`). The panel reported key status (`is_window_active() == true`) while another app stayed frontmost. Typing on a physical keyboard into the panel was not tested. GPUI 0.2.2 `truncate()` clips without an ellipsis inside a shrinking flex row (a nowrap text caches its first, unclipped measurement); `text_ellipsis().line_clamp(1)` draws the ellipsis.
- Risks: GPUI's API changes often; some `gpui-component` parts are GPL v3 (check before use); no stability guarantee found for the tray forks. Pin versions.

**Visual reference.** `docs/superpowers/specs/assets/2026-11-12-job-agent-popover-mockup.html` (open in a browser). It is HTML, not the real UI. Company names, match percentages, the 17-per-day goal and the Pip artwork are made-up placeholders.

## My calls (the user did not decide these; builder may overrule with a reason)

- **Target:** macOS 14 or later, matching Oyenza.
- **Storage:** local only (SQLite), secrets in the macOS Keychain.
- **Model use:** the Claude API for CV tailoring and for turning a job posting into structured requirements. Matching against the user's rules should be deterministic code, not model judgement. Pick the model by cost and quality.
- **Finding jobs:** a job-search aggregator API (JSearch or Adzuna; both need keys and terms review) for LinkedIn-sourced listings, plus public job feeds of applicant tracking systems for company pages (Greenhouse job lists are public). Do not scrape LinkedIn directly.
- **"Send" mechanics:** the tap must produce an actual submission under the user's explicit approval for that job. How is left to the builder, with one preference: use the least automation on LinkedIn (for example open the job page in the user's own browser with the tailored CV and answers ready, so the user's own click finishes it). Company career forms may need driven-browser or computer-use automation, run in a separate browser window or profile so it does not take over the user's mouse.
- **Mascot:** Pip, a paper plane (my idea; the user saw it and did not object).
- **When the agent runs:** in its own separate browser profile and window, so it never takes over the user's mouse, and only while the Mac is awake. A user-set cost cap per application and per day stops the agent when reached and raises a "needs you".
- **Review before Send:** a "Ready" job shows exactly what will be sent (tailored CV preview, answers to form questions) in the popover. The tap authorises that content. After the tap, company career forms may run unattended in the separate window. Anything unexpected on the form (a new question, a captcha) stops the run and becomes "needs you".

## Constraints and risks

- Job postings are text from strangers. The agent that reads them must not be able to act on instructions inside them: give it only the tools it needs (profile read, CV write, browser window) and no wider access to the Mac.
- LinkedIn and some career forms may use captchas or block automation. When blocked, the job becomes "needs you" with the reason, not a silent failure.
- The Mac must be awake for the agent to work; define behaviour on sleep.
- Cost: every model call and any computer-use step costs money. Unmeasured.

## Left to the builder

Data schema, polling cadence, job-matching details, prompt design, how rules are edited, the exact notification timing, app name, mascot artwork, and test strategy.

## Open

- **Which model and budget** the user is willing to pay for per application (the cap exists; its default value does not).
