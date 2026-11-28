//! Job Hunter's "Rules & Sources" slide-over: hard filters, deal-breakers (editable), watched
//! sources and the agent's apply mode, saved to `/v1/preferences`.

use super::hunter::{ago, run, HuntField, DEMO_NOTE, SHORTLIST_SCORE, TAG_MAX_CHARS};
use super::hunter_demo as demo;
use super::hunter_view::link;
use super::theme::{self as t, ink, tint};
use super::view::{dot, icon, mono, text};
use super::TrackerWindow;
use crate::text_field::TextEdit;
use chrono::Utc;
use gpui::{div, prelude::*, px, rgb, Context, Div, FontWeight, SharedString, Window};
use serde_json::{json, Value};

/// The sheet's working copy; nothing is saved until "Save & Rescan".
pub(super) struct RulesDraft {
    pub prefs: Value,
    pub sources: Value,
    /// `Some` while a new deal-breaker is being typed.
    pub tag: Option<TextEdit>,
}

/// The fit score below which matches are skipped.
pub(super) fn min_score(prefs: &Value) -> u64 {
    prefs["policy"]["min_score"].as_u64().unwrap_or(SHORTLIST_SCORE)
}

pub(super) fn exclusions(prefs: &Value) -> Vec<String> {
    prefs["exclusions"].as_array().into_iter().flatten().filter_map(|v| v.as_str().map(str::to_string)).collect()
}

/// The header's "Rules (n)": the fit-score floor plus each deal-breaker.
pub(super) fn rules_count(prefs: &Value) -> usize {
    1 + exclusions(prefs).len()
}

/// "Prepare for Manual Apply" when `policy.autonomy` is `prepare`; else "Discovery Only".
pub(super) fn prepare_mode(prefs: &Value) -> bool {
    prefs["policy"]["autonomy"] == "prepare"
}

fn salary_label(prefs: &Value) -> String {
    let Some(annual) = prefs["salary_min"].as_u64().and_then(|n| u32::try_from(n).ok()) else {
        return "Not set".into();
    };
    let currency = prefs["salary_currency"].as_str().unwrap_or("USD").to_string();
    let long = super::model::comp(&career_protocol::Compensation { annual, currency, detail: None }).long;
    format!("{}+", long.trim_end_matches(" / yr"))
}

fn visa_location(prefs: &Value) -> String {
    let places: Vec<&str> = prefs["locations"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
    let mut parts = Vec::new();
    if prefs["visa_needed"] == true {
        parts.push("H-1B Sponsor".to_string());
    }
    if !places.is_empty() {
        parts.push(places.join(" / "));
    } else if let Some(r) = prefs["remote"].as_str().filter(|r| *r != "any") {
        parts.push(format!("{}{}", r[..1].to_uppercase(), &r[1..]));
    }
    if parts.is_empty() {
        "Any".into()
    } else {
        parts.join(" · ")
    }
}

/// Watched sources by kind: (label, count) for career pages, Greenhouse & Lever, Ashby & YC.
fn source_groups(sources: &Value) -> [(&'static str, usize); 3] {
    let mut n = [0; 3];
    for s in sources["sources"].as_array().into_iter().flatten() {
        let i = match s["ats"].as_str().unwrap_or("") {
            "greenhouse" | "lever" => 1,
            "ashby" | "wellfound" | "yc" => 2,
            _ => 0,
        };
        n[i] += 1;
    }
    [("Company Career Pages", n[0]), ("Greenhouse & Lever Boards", n[1]), ("Ashby & YC / Wellfound", n[2])]
}

impl TrackerWindow {
    pub(super) fn hunt_open_rules(&mut self, cx: &mut Context<Self>) {
        self.hunter.add = None;
        let sources = if self.hunter.demo { demo::sources() } else { json!({"sources": []}) };
        self.hunter.rules = Some(RulesDraft { prefs: self.hunter.prefs.clone(), sources, tag: None });
        cx.notify();
        let Some(source) = self.hunt_api() else { return };
        run(
            cx,
            move || {
                let api = source.api().ok_or("Not signed in to the server")?;
                Ok::<_, String>((api.get_preferences()?, api.list_sources()?))
            },
            |this, result, cx| {
                match (result, &mut this.hunter.rules) {
                    (Ok((prefs, sources)), Some(r)) => {
                        r.prefs = prefs;
                        r.sources = sources;
                    }
                    (Err(e), _) => this.hunt_say(false, format!("Could not load your rules: {e}")),
                    _ => {}
                }
                cx.notify();
            },
        );
    }

    pub(super) fn hunt_close_rules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hunter.rules = None;
        window.focus(&self.root_focus);
        cx.notify();
    }

    fn hunt_draft(&mut self, f: impl FnOnce(&mut RulesDraft)) {
        if let Some(r) = &mut self.hunter.rules {
            f(r);
        }
    }

    fn hunt_remove_tag(&mut self, tag: String, cx: &mut Context<Self>) {
        self.hunt_draft(|r| {
            let kept: Vec<String> = exclusions(&r.prefs).into_iter().filter(|t| *t != tag).collect();
            r.prefs["exclusions"] = json!(kept);
        });
        cx.notify();
    }

    fn hunt_start_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hunt_draft(|r| r.tag = Some(TextEdit::new(false, TAG_MAX_CHARS)));
        window.focus(self.hunter.focus_of(HuntField::Tag));
        cx.notify();
    }

    pub(super) fn hunt_add_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hunt_draft(|r| {
            let typed = r.tag.take().map(|e| e.text.trim().to_string()).unwrap_or_default();
            let mut tags = exclusions(&r.prefs);
            if !typed.is_empty() && !tags.iter().any(|t| t.eq_ignore_ascii_case(&typed)) {
                tags.push(typed);
                r.prefs["exclusions"] = json!(tags);
            }
        });
        window.focus(&self.root_focus);
        cx.notify();
    }

    pub(super) fn hunt_cancel_tag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.hunt_draft(|r| r.tag = None);
        window.focus(&self.root_focus);
        cx.notify();
    }

    fn hunt_set_mode(&mut self, prepare: bool, cx: &mut Context<Self>) {
        self.hunt_draft(|r| {
            if !r.prefs["policy"].is_object() {
                r.prefs["policy"] = json!({});
            }
            r.prefs["policy"]["autonomy"] = json!(if prepare { "prepare" } else { "discover" });
        });
        cx.notify();
    }

    /// "Reset defaults": no deal-breakers, Discovery Only. Other preferences are kept.
    fn hunt_reset_rules(&mut self, cx: &mut Context<Self>) {
        self.hunt_draft(|r| r.prefs["exclusions"] = json!([]));
        self.hunt_set_mode(false, cx);
    }

    /// "Save & Rescan": writes the draft back whole (the PUT replaces every field), then
    /// sweeps the sources with the new rules.
    fn hunt_save_rules(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(prefs) = self.hunter.rules.as_ref().map(|r| r.prefs.clone()) else { return };
        let Some(source) = self.hunt_api() else {
            return self.hunt_say(false, DEMO_NOTE);
        };
        self.hunt_close_rules(window, cx);
        self.hunter.busy = true;
        run(
            cx,
            move || {
                let api = source.api().ok_or("Not signed in to the server")?;
                api.put_preferences(&prefs)?;
                // A paused agent refuses sweeps; the rules are saved either way.
                let _ = api.run_discovery();
                Ok::<_, String>(prefs)
            },
            |this, result, cx| {
                this.hunter.busy = false;
                match result {
                    Ok(prefs) => {
                        this.hunter.prefs = prefs;
                        this.hunt_say(true, "Rules saved — rescanning your sources");
                    }
                    Err(e) => this.hunt_say(false, format!("Could not save your rules: {e}")),
                }
                this.hunt_refresh(cx);
                cx.notify();
            },
        );
    }

    fn rules_tags(&self, r: &RulesDraft, window: &Window, cx: &mut Context<Self>) -> Div {
        let chips: Vec<_> = exclusions(&r.prefs).into_iter().map(|tag| {
            let gone = tag.clone();
            div()
                .id(SharedString::from(format!("hunt-tag-{tag}")))
                .flex_none()
                .px(px(10.))
                .py(px(4.))
                .rounded_full()
                .bg(rgb(t::PANEL))
                .border_1()
                .border_color(ink(0x18))
                .cursor_pointer()
                .child(text(9.5, FontWeight::MEDIUM, rgb(t::INK_BODY)).child(format!("{tag} ×")))
                .on_click(cx.listener(move |this, _, _, cx| this.hunt_remove_tag(gone.clone(), cx)))
        }).collect();
        let add = match &r.tag {
            Some(_) => self.hunt_input(HuntField::Tag, "Deal-breaker", 18, window, cx).w(px(150.)).py(px(4.)).into_any_element(),
            None => div()
                .id("hunt-tag-add")
                .flex_none()
                .px(px(10.))
                .py(px(4.))
                .rounded_full()
                .border_1()
                .border_color(tint(t::ACCENT, 0x55))
                .cursor_pointer()
                .child(text(9.5, FontWeight::SEMIBOLD, rgb(t::ACCENT)).child("+ Add"))
                .on_click(cx.listener(|this, _, window, cx| this.hunt_start_tag(window, cx)))
                .into_any_element(),
        };
        div().flex().flex_wrap().items_center().gap(px(6.)).children(chips).child(add)
    }

    fn rules_mode(&self, prepare: bool, cx: &mut Context<Self>) -> Div {
        let option = |id: &'static str, on: bool, title: &'static str, sub: &'static str, value: bool| {
            div()
                .id(id)
                .flex()
                .gap(px(9.))
                .px(px(11.))
                .py(px(9.))
                .rounded(px(9.))
                .border_1()
                .border_color(if on { tint(t::ACCENT, 0x55) } else { ink(0x14) })
                .when(on, |d| d.bg(rgb(t::PANEL)))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.hunt_set_mode(value, cx)))
                .child(
                    div()
                        .mt(px(1.))
                        .size(px(13.))
                        .flex_none()
                        .rounded_full()
                        .bg(rgb(t::SURFACE))
                        .border_color(rgb(if on { t::ACCENT } else { t::INK_3 }))
                        .map(|d| if on { d.border_4() } else { d.border_1() }),
                )
                .child(
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(text(10.5, FontWeight::SEMIBOLD, rgb(t::INK)).child(title))
                        .child(text(9.5, FontWeight::NORMAL, rgb(t::INK_2)).child(sub)),
                )
        };
        div()
            .flex()
            .flex_col()
            .gap(px(7.))
            .child(mono(8.5, FontWeight::SEMIBOLD, rgb(t::INK_3)).child("AGENT APPLY MODE"))
            .child(option("hunt-mode-prepare", prepare, "Prepare for Manual Apply", "Auto-tailor CV & pre-fill ATS forms; always pause for your click.", true))
            .child(option("hunt-mode-discover", !prepare, "Discovery Only", "Surface grounded Fit Briefs only; you open links & apply yourself.", false))
    }

    /// The slide-over and its dimmed backdrop, when open.
    pub(super) fn hunt_rules_sheet(&self, window: &Window, cx: &mut Context<Self>) -> Option<Div> {
        let r = self.hunter.rules.as_ref()?;
        let row = |label: &'static str, value: String, color: u32| {
            div()
                .flex()
                .justify_between()
                .items_center()
                .py(px(7.))
                .border_b_1()
                .border_color(ink(0x10))
                .child(text(10.5, FontWeight::NORMAL, rgb(t::INK_BODY)).child(label))
                .child(mono(10., FontWeight::SEMIBOLD, rgb(color)).child(value))
        };
        let groups = source_groups(&r.sources);
        let active: usize = groups.iter().map(|(_, n)| n).sum();
        let synced = self.hunter.synced_at.map_or("Not synced yet".to_string(), |at| format!("Synced {}", ago(at, Utc::now())));
        let sources = groups.into_iter().map(|(name, n)| {
            let right = match (name, n) {
                ("Company Career Pages", n) => format!("{n} URLs"),
                (_, 0) => "Not connected".into(),
                _ => "Connected".into(),
            };
            div()
                .flex()
                .justify_between()
                .items_center()
                .py(px(6.5))
                .border_b_1()
                .border_color(ink(0x10))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(7.))
                        .child(dot(6., if n > 0 { rgb(t::TEAL) } else { ink(0x33) }))
                        .child(text(10.5, FontWeight::NORMAL, rgb(t::INK)).child(name)),
                )
                .child(mono(9., FontWeight::MEDIUM, rgb(t::INK_2)).child(right))
        });
        let eyebrow = |s: &'static str| mono(8.5, FontWeight::SEMIBOLD, rgb(t::INK_3)).child(s);
        let sheet = div()
            .id("hunt-rules")
            .w(px(444.))
            .h_full()
            .flex_none()
            .flex()
            .flex_col()
            .justify_between()
            .pt(px(20.))
            .px(px(24.))
            .pb(px(18.))
            .bg(rgb(t::SURFACE))
            .border_l_1()
            .border_color(ink(0x1f))
            .shadow_lg()
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(16.))
                    .child(
                        div()
                            .flex()
                            .justify_between()
                            .items_center()
                            .pb(px(10.))
                            .border_b_1()
                            .border_color(ink(0x14))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(text(16., FontWeight::SEMIBOLD, rgb(t::INK)).child("Rules & Sources"))
                                    .child(text(10., FontWeight::NORMAL, rgb(t::INK_2)).child("Controls what Job Hunter scouts, skips, and pre-drafts.")),
                            )
                            .child(close_button("hunt-rules-close").on_click(cx.listener(|this, _, window, cx| this.hunt_close_rules(window, cx)))),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(eyebrow("HARD FILTERS · MUST MATCH"))
                            .child(row("Minimum Fit Score", format!("≥ {}%", min_score(&r.prefs)), t::TEAL_INK))
                            .child(row("Base Salary Floor", salary_label(&r.prefs), t::INK))
                            .child(row("Visa & Location", visa_location(&r.prefs), t::INK)),
                    )
                    .child(div().flex().flex_col().gap(px(7.)).child(eyebrow("DEAL-BREAKERS · AUTO-SKIPPED QUIETLY")).child(self.rules_tags(r, window, cx)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .child(mono(8.5, FontWeight::SEMIBOLD, rgb(t::INK_3)).child(format!("WATCHED SOURCES · {active} ACTIVE")))
                                    .child(mono(8.5, FontWeight::NORMAL, rgb(t::TEAL_INK)).child(synced)),
                            )
                            .children(sources),
                    )
                    .child(self.rules_mode(prepare_mode(&r.prefs), cx)),
            )
            .child(
                div()
                    .flex()
                    .justify_between()
                    .items_center()
                    .pt(px(12.))
                    .border_t_1()
                    .border_color(ink(0x14))
                    .child(link("hunt-rules-reset", "Reset defaults", t::INK_3).on_click(cx.listener(|this, _, _, cx| this.hunt_reset_rules(cx))))
                    .child(
                        div()
                            .id("hunt-rules-save")
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .px(px(16.))
                            .py(px(8.))
                            .rounded_full()
                            .bg(rgb(t::INK))
                            .cursor_pointer()
                            .child(icon("icons/lucide/refresh-cw.svg", 11., t::SURFACE))
                            .child(text(10., FontWeight::SEMIBOLD, rgb(t::SURFACE)).child("Save & Rescan"))
                            .on_click(cx.listener(|this, _, window, cx| this.hunt_save_rules(window, cx))),
                    ),
            );
        Some(
            div()
                .absolute()
                .inset_0()
                .flex()
                .child(
                    div()
                        .id("hunt-rules-backdrop")
                        .flex_1()
                        .h_full()
                        .bg(ink(0x29))
                        .on_click(cx.listener(|this, _, window, cx| this.hunt_close_rules(window, cx))),
                )
                .child(sheet),
        )
    }
}

/// The round × in the sheet's and the modal's corner.
pub(super) fn close_button(id: &'static str) -> gpui::Stateful<Div> {
    div()
        .id(id)
        .size(px(26.))
        .flex_none()
        .flex()
        .items_center()
        .justify_center()
        .rounded_full()
        .bg(rgb(t::PANEL))
        .cursor_pointer()
        .child(icon("icons/lucide/x.svg", 13., t::INK_2))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hard_filters_read_like_the_design() {
        let p = demo::prefs();
        assert_eq!(min_score(&p), 88);
        assert_eq!(salary_label(&p), "$185,000+");
        assert_eq!(visa_location(&p), "H-1B Sponsor · Remote US / SF");
        assert_eq!(rules_count(&p), 4);
        assert!(prepare_mode(&p));
    }

    #[test]
    fn unset_rules_fall_back_to_the_server_defaults() {
        let p = json!({});
        assert_eq!(min_score(&p), SHORTLIST_SCORE);
        assert_eq!(salary_label(&p), "Not set");
        assert_eq!(visa_location(&p), "Any");
        assert_eq!(visa_location(&json!({"remote": "remote"})), "Remote");
        assert_eq!(rules_count(&p), 1);
        assert!(!prepare_mode(&p));
    }

    #[test]
    fn sources_group_by_board() {
        assert_eq!(
            source_groups(&demo::sources()),
            [("Company Career Pages", 34), ("Greenhouse & Lever Boards", 4), ("Ashby & YC / Wellfound", 4)]
        );
    }
}
