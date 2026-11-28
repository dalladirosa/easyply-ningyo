//! Job Hunter's Watchlist (pen.dev "Watchlist Edge States" + "Closed Job URL Fallback"):
//! the boards discovery watches, each shown in the state its last check left it — a match
//! open, a role that closed (draft archived), a board that stopped answering — and the
//! "Watch a Company" modal, which turns a dead job link into watching its parent board.

use super::hunter::{ago, id_of, parse_ts, run, HuntField, DEMO_NOTE};
use super::model::Nav;
use super::TrackerWindow;
use crate::text_field::TextEdit;
use chrono::{DateTime, Duration, Utc};
use gpui::{Context, Window};
use serde_json::{json, Value};

const URL_MAX_CHARS: usize = 2_048;
pub(super) const ROLE_MAX_CHARS: usize = 60;
/// How long a closed role keeps its row in "Role Closed" (and the banner up).
const CLOSED_FRESH_HOURS: i64 = 24;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum HuntView {
    Matches,
    Watchlist,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WatchTab {
    All,
    Open,
    None,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum PillTone {
    Good,
    Muted,
    Faint,
    Warn,
}

/// What a watched board's row says and offers.
#[derive(Clone, Debug, PartialEq)]
pub(super) enum WatchAction {
    /// "Review →" opens this match in the Matches view.
    Review(String),
    /// "Update URL →" re-points a board that stopped answering.
    UpdateUrl,
    /// The alert bell.
    Bell,
}

#[derive(Clone, Debug, PartialEq)]
pub(super) struct WatchRow {
    pub ats: String,
    pub token: String,
    pub name: String,
    pub tag: String,
    pub warn: bool,
    pub sub: String,
    pub pill: String,
    pub tone: PillTone,
    pub action: WatchAction,
    pub alert: bool,
    /// Counts toward "Open Now".
    pub open: bool,
}

pub(super) struct WatchModal {
    pub url: TextEdit,
    /// The last `/v1/sources/resolve` answer, and the URL it answered.
    pub resolved: Option<(String, Value)>,
    pub roles: Vec<String>,
    /// `Some` while a role keyword is being typed.
    pub tag: Option<TextEdit>,
    pub alert: bool,
    /// "Update URL": the board this one replaces.
    pub replace: Option<(String, String)>,
    pub error: Option<String>,
    pub checking: bool,
}

pub(super) fn ats_label(ats: &str) -> &str {
    match ats {
        "greenhouse" => "Greenhouse",
        "lever" => "Lever",
        "ashby" => "Ashby",
        other => other,
    }
}

/// The public board URL for a watched source.
pub(super) fn board_url(ats: &str, token: &str) -> String {
    match ats {
        "lever" => format!("jobs.lever.co/{token}"),
        "ashby" => format!("jobs.ashbyhq.com/{token}"),
        _ => format!("boards.greenhouse.io/{token}"),
    }
}

fn ts(v: &Value) -> Option<DateTime<Utc>> {
    v.as_str().and_then(parse_ts)
}

/// One watched board's row, from its last check, its recently closed roles and the open
/// matches in the queue.
pub(super) fn watch_row(src: &Value, queue: &[Value], now: DateTime<Utc>) -> WatchRow {
    let ats = src["ats"].as_str().unwrap_or("").to_string();
    let token = src["token"].as_str().unwrap_or("").to_string();
    let name = src["company"].as_str().filter(|c| !c.is_empty()).unwrap_or(&token).to_string();
    let roles: Vec<&str> = src["roles"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let watching = if roles.is_empty() { "Watching: every role".to_string() } else { format!("Watching: {}", roles.join(", ")) };
    let check = &src["check"];
    let checked = ts(&check["checked_at"]).map_or("Sweep pending".to_string(), |t| format!("Checked {}", ago(t, now)));
    let closed: Vec<&Value> = src["closed"].as_array().into_iter().flatten().collect();
    let fresh_closed = closed.first().filter(|c| ts(&c["closed_at"]).is_some_and(|t| now - t < Duration::hours(CLOSED_FRESH_HOURS)));
    let closed_titles: Vec<&str> = closed.iter().filter_map(|c| c["title"].as_str()).collect();
    let lower = name.to_lowercase();
    let matches: Vec<&Value> = queue
        .iter()
        .filter(|a| a["company"].as_str().is_some_and(|c| c.to_lowercase() == lower || c.to_lowercase() == token.to_lowercase()))
        .filter(|a| !closed_titles.contains(&a["role"].as_str().unwrap_or("")))
        .collect();
    let alert = src["alert"].as_bool().unwrap_or(false);
    let base = WatchRow {
        ats: ats.clone(),
        token: token.clone(),
        name,
        tag: format!("{} ATS", ats_label(&ats)),
        warn: false,
        sub: format!("{watching}  ·  {checked}"),
        pill: String::new(),
        tone: PillTone::Muted,
        action: WatchAction::Bell,
        alert,
        open: false,
    };
    if check["ok"] == false {
        let since = ts(&check["failing_since"]).map_or(String::new(), |t| format!(" since {}", ago(t, now)));
        let code = check["status_code"].as_i64();
        let why = match code {
            Some(404) => " (company may have moved ATS)".to_string(),
            Some(c) => format!(" (HTTP {c})"),
            None => String::new(),
        };
        return WatchRow {
            tag: match code {
                Some(c) => format!("{} URL · {c}", ats_label(&ats)),
                None => format!("{} URL", ats_label(&ats)),
            },
            warn: true,
            sub: format!("Board unreachable{since}{why}  ·  Retrying each sweep"),
            pill: "Board Unreachable".into(),
            tone: PillTone::Warn,
            action: WatchAction::UpdateUrl,
            ..base
        };
    }
    if let Some(best) = matches.iter().max_by_key(|a| a["score"].as_u64().unwrap_or(0)) {
        let score = best["score"].as_u64().map_or(String::new(), |s| format!(" · {s}%"));
        return WatchRow {
            pill: format!("{} Match Open{score}", matches.len()),
            tone: PillTone::Good,
            action: WatchAction::Review(id_of(best)),
            open: true,
            ..base
        };
    }
    if let Some(c) = fresh_closed {
        let when = ts(&c["closed_at"]).map_or(String::new(), |t| ago(t, now));
        let draft = if c["draft"] == true { "  ·  Draft archived · Package kept" } else { "" };
        return WatchRow {
            sub: format!("{} closed {when}{draft}", c["title"].as_str().unwrap_or("A role")),
            pill: format!("Role Closed · {when}"),
            ..base
        };
    }
    let open = check["open_count"].as_i64().unwrap_or(0);
    let matching = check["matching_count"].as_i64().unwrap_or(0);
    match (check.is_null(), open, matching) {
        (true, _, _) => WatchRow { pill: "Not Checked Yet".into(), tone: PillTone::Faint, ..base },
        (false, 0, _) => WatchRow { sub: format!("{}  ·  0 open roles", base.sub), pill: "No Open Positions".into(), tone: PillTone::Faint, ..base },
        (false, n, 0) => WatchRow { sub: format!("{}  ·  {n} other roles open", base.sub), pill: "0 Matching Roles".into(), ..base },
        (false, _, m) => WatchRow { pill: format!("{m} Matching Role{}", if m == 1 { "" } else { "s" }), tone: PillTone::Good, open: true, ..base },
    }
}

/// The amber strip above the list: the latest role that closed with an unsubmitted draft.
pub(super) fn closed_banner(sources: &Value, now: DateTime<Utc>) -> Option<String> {
    sources["sources"]
        .as_array()?
        .iter()
        .flat_map(|s| {
            let company = s["company"].as_str().or(s["token"].as_str()).unwrap_or("").to_string();
            s["closed"].as_array().into_iter().flatten().map(move |c| (company.clone(), c))
        })
        .filter(|(_, c)| c["draft"] == true)
        .filter_map(|(company, c)| ts(&c["closed_at"]).map(|t| (t, company, c)))
        .filter(|(t, _, _)| now - *t < Duration::hours(CLOSED_FRESH_HOURS))
        .max_by_key(|(t, _, _)| *t)
        .map(|(t, company, c)| {
            format!("{company} — {} closed {}. Unsubmitted draft archived (package kept).", c["title"].as_str().unwrap_or("a role"), ago(t, now))
        })
}

impl TrackerWindow {
    pub(super) fn hunt_set_view(&mut self, view: HuntView, cx: &mut Context<Self>) {
        self.hunter.view = view;
        cx.notify();
    }

    pub(super) fn hunt_watch_tab(&mut self, tab: WatchTab, cx: &mut Context<Self>) {
        self.hunter.watch_tab = tab;
        cx.notify();
    }

    /// "Review →": the board's best open match, in the Matches view.
    pub(super) fn hunt_review_match(&mut self, app: String, cx: &mut Context<Self>) {
        self.hunter.view = HuntView::Matches;
        self.hunt_select(app, cx);
    }

    pub(super) fn hunt_view_archived(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_tracker(Nav::Archived, window, cx);
    }

    /// The bell on a row: alerts (and pre-drafts) when a matching role opens.
    pub(super) fn hunt_bell(&mut self, ats: String, token: String, alert: bool, cx: &mut Context<Self>) {
        let msg = if alert { "Alerts on — WorkCat will pre-draft new matches" } else { "Alerts off for this company" };
        self.hunt_act(cx, msg, move |api| api.set_source_alert(&ats, &token, alert));
    }

    pub(super) fn hunt_open_watch(&mut self, replace: Option<(String, String)>, window: &mut Window, cx: &mut Context<Self>) {
        self.hunter.rules = None;
        self.hunter.add = None;
        self.hunter.watch_modal = Some(WatchModal {
            url: TextEdit::new(false, URL_MAX_CHARS),
            resolved: None,
            roles: Vec::new(),
            tag: None,
            alert: true,
            replace,
            error: None,
            checking: false,
        });
        window.focus(self.hunter.focus_of(HuntField::WatchUrl));
        cx.notify();
    }

    pub(super) fn hunt_close_watch(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hunter.watch_modal = None;
        window.focus(&self.root_focus);
        cx.notify();
    }

    /// Asks the server what board the pasted link belongs to, and whether it is still open.
    pub(super) fn hunt_resolve(&mut self, cx: &mut Context<Self>) {
        let source = self.hunt_api();
        let Some(m) = &mut self.hunter.watch_modal else { return };
        let url = m.url.text.trim().to_string();
        if !(url.starts_with("https://") || url.starts_with("http://")) {
            m.error = Some("Paste a full http(s) link".into());
            return cx.notify();
        }
        if self.hunter.demo {
            m.roles = demo_resolve(&url)["roles"].as_array().into_iter().flatten().filter_map(|r| r.as_str().map(str::to_string)).collect();
            m.resolved = Some((url.clone(), demo_resolve(&url)));
            m.error = None;
            return cx.notify();
        }
        let Some(source) = source else { return };
        m.checking = true;
        m.error = None;
        cx.notify();
        run(
            cx,
            {
                let url = url.clone();
                move || source.api().ok_or("Not signed in to the server".to_string())?.resolve_source(&url)
            },
            move |this, result, cx| {
                if let Some(m) = &mut this.hunter.watch_modal {
                    m.checking = false;
                    match result {
                        Ok(v) => {
                            m.roles = v["roles"].as_array().into_iter().flatten().filter_map(|r| r.as_str().map(str::to_string)).collect();
                            m.resolved = Some((url, v));
                        }
                        Err(e) => m.error = Some(e),
                    }
                }
                cx.notify();
            },
        );
    }

    /// Enter in the URL field: resolve a new link, or watch the one already resolved.
    pub(super) fn hunt_watch_submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = &self.hunter.watch_modal else { return };
        let fresh = m.resolved.as_ref().is_some_and(|(u, _)| *u == m.url.text.trim());
        if fresh {
            self.hunt_watch_save(window, cx);
        } else {
            self.hunt_resolve(cx);
        }
    }

    pub(super) fn hunt_watch_save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(m) = &self.hunter.watch_modal else { return };
        let Some((url, _)) = m.resolved.clone() else {
            return self.hunt_resolve(cx);
        };
        let (roles, alert, replace) = (m.roles.clone(), m.alert, m.replace.clone());
        if self.hunt_api().is_none() {
            return self.hunt_say(false, DEMO_NOTE);
        }
        self.hunt_close_watch(window, cx);
        self.hunter.view = HuntView::Watchlist;
        let msg: &'static str = if replace.is_some() { "Board updated — sweeping it now" } else { "Watching — WorkCat sweeps the board now" };
        self.hunt_act(cx, msg, move |api| {
            api.add_source(&url, &roles, alert, replace.as_ref().map(|(a, t)| (a.as_str(), t.as_str())))
        });
    }

    pub(super) fn hunt_watch_alert(&mut self, cx: &mut Context<Self>) {
        if let Some(m) = &mut self.hunter.watch_modal {
            m.alert = !m.alert;
        }
        cx.notify();
    }

    pub(super) fn hunt_watch_remove_role(&mut self, role: String, cx: &mut Context<Self>) {
        if let Some(m) = &mut self.hunter.watch_modal {
            m.roles.retain(|r| *r != role);
        }
        cx.notify();
    }

    pub(super) fn hunt_watch_start_role(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(m) = &mut self.hunter.watch_modal {
            m.tag = Some(TextEdit::new(false, ROLE_MAX_CHARS));
        }
        window.focus(self.hunter.focus_of(HuntField::WatchTag));
        cx.notify();
    }

    pub(super) fn hunt_watch_add_role(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(m) = &mut self.hunter.watch_modal {
            let typed = m.tag.take().map(|t| t.text.trim().to_string()).unwrap_or_default();
            if !typed.is_empty() && !m.roles.iter().any(|r| r.eq_ignore_ascii_case(&typed)) {
                m.roles.push(typed);
            }
        }
        window.focus(self.hunter.focus_of(HuntField::WatchUrl));
        cx.notify();
    }

    pub(super) fn hunt_watch_cancel_role(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(m) = &mut self.hunter.watch_modal {
            m.tag = None;
        }
        window.focus(self.hunter.focus_of(HuntField::WatchUrl));
        cx.notify();
    }
}

/// The design's watched companies, shaped like `GET /v1/sources`.
pub(super) fn demo_sources(now: DateTime<Utc>) -> Value {
    let t = |mins: i64| (now - Duration::minutes(mins)).to_rfc3339();
    let ok = |open: i64, matching: i64| json!({"checked_at": t(4), "ok": true, "status_code": null, "open_count": open, "matching_count": matching});
    json!({"sources": [
        {"ats": "lever", "token": "anthropic", "company": "Anthropic", "roles": ["Product Designer", "Interfaces"], "alert": true, "check": ok(31, 1), "closed": []},
        {"ats": "greenhouse", "token": "raycast", "company": "Raycast", "roles": ["macOS Designer", "Design Engineer"], "alert": true, "check": ok(9, 1), "closed": []},
        {"ats": "greenhouse", "token": "vercel", "company": "Vercel", "roles": ["Design Engineer"], "alert": true, "check": ok(22, 0),
         "closed": [{"title": "Staff Design Engineer", "closed_at": t(18), "draft": true}]},
        {"ats": "greenhouse", "token": "notion", "company": "Notion", "roles": ["Product Designer"], "alert": true,
         "check": {"checked_at": t(4), "ok": false, "status_code": 404, "error": "HTTP 404", "failing_since": t(2 * 24 * 60), "open_count": 0, "matching_count": 0}, "closed": []},
        {"ats": "ashby", "token": "linear", "company": "Linear", "roles": ["Staff Product Designer"], "alert": true, "check": ok(4, 0), "closed": []},
        {"ats": "ashby", "token": "cursor", "company": "Cursor (Anysphere)", "roles": ["Design Engineer", "Product Designer"], "alert": true, "check": ok(0, 0), "closed": []},
    ]})
}

/// Demo resolve: a job link reads as the design's closed Figma listing, a board as open.
fn demo_resolve(url: &str) -> Value {
    let job = url.contains("/jobs/") || url.matches('/').count() > 4;
    json!({
        "ats": "greenhouse", "token": "figma", "company": "Figma",
        "listing": if job { "closed" } else { "board" }, "title": if job { json!("Staff Design Engineer") } else { Value::Null },
        "open_count": 14, "matching_count": 0,
        "roles": ["Staff Design Engineer", "Design Systems", "Product Designer"],
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn now() -> DateTime<Utc> {
        parse_ts("2026-11-28T12:00:00Z").unwrap()
    }

    fn rows() -> Vec<WatchRow> {
        let queue = vec![
            json!({"id": "a1", "company": "Anthropic", "role": "Product Designer, Interfaces", "score": 91}),
            json!({"id": "v1", "company": "Vercel", "role": "Staff Design Engineer", "score": 96}),
        ];
        demo_sources(now())["sources"].as_array().unwrap().iter().map(|s| watch_row(s, &queue, now())).collect()
    }

    #[test]
    fn rows_read_like_the_design() {
        let r = rows();
        assert_eq!((r[0].pill.as_str(), &r[0].action), ("1 Match Open · 91%", &WatchAction::Review("a1".into())));
        assert_eq!(r[0].tag, "Lever ATS");
        // Vercel's queued role is the one that closed, so the row reports the closure.
        assert_eq!(r[2].pill, "Role Closed · 18m ago");
        assert!(r[2].sub.contains("Draft archived"));
        assert_eq!((r[3].pill.as_str(), r[3].tag.as_str(), r[3].warn), ("Board Unreachable", "Greenhouse URL · 404", true));
        assert_eq!(r[3].action, WatchAction::UpdateUrl);
        assert!(r[3].sub.starts_with("Board unreachable since 2d"));
        assert_eq!(r[4].pill, "0 Matching Roles");
        assert!(r[4].sub.ends_with("4 other roles open"));
        assert_eq!(r[5].pill, "No Open Positions");
        assert_eq!(r.iter().filter(|w| w.open).count(), 2, "Anthropic and Raycast (1 matching) are open now");
    }

    #[test]
    fn unchecked_and_stale_closures() {
        let src = json!({"ats": "ashby", "token": "acme", "roles": [], "check": null,
                         "closed": [{"title": "Old", "closed_at": "2026-11-20T12:00:00Z", "draft": true}]});
        let r = watch_row(&src, &[], now());
        assert_eq!((r.name.as_str(), r.pill.as_str()), ("acme", "Not Checked Yet"));
        assert!(r.sub.starts_with("Watching: every role"));
        assert!(closed_banner(&json!({"sources": [src]}), now()).is_none(), "a week-old closure has no banner");
    }

    #[test]
    fn banner_names_the_latest_closed_draft() {
        assert_eq!(
            closed_banner(&demo_sources(now()), now()).as_deref(),
            Some("Vercel — Staff Design Engineer closed 18m ago. Unsubmitted draft archived (package kept).")
        );
        assert_eq!(board_url("ashby", "linear"), "jobs.ashbyhq.com/linear");
        assert_eq!(demo_resolve("https://boards.greenhouse.io/figma/jobs/7492014")["listing"], "closed");
    }
}
