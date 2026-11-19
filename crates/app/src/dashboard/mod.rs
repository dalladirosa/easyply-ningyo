//! The dashboard window: a normal window with a side menu (Profile, CVs, Connection).

pub mod theme;
mod connection;
mod connection_page;
mod cv_preview;
mod cvs_cards;
mod cvs_export;
mod cvs_fake;
mod cvs_input;
mod cvs_page;
mod cvs_state;
mod cvs_view;
pub mod jobs;
mod profile_model;
mod profile_page;
mod profile_review;
mod profile_state;
mod profile_view;
mod apply_window;
mod server_page;
mod onboarding;

use crate::island::font_name;
use career_agent::secret::{key_from_env, keychain};
use connection_page::ConnectionPage;
use cvs_page::CvsPage;
use gpui::{
    div, prelude::*, px, rgb, size, App, Bounds, Context, Entity, Global, IntoElement, Render,
    SharedString, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions,
};
use career_core::Store;
use profile_page::ProfilePage;
use std::rc::Rc;

/// A page of the dashboard window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DashboardPage {
    Overview,
    Applications,
    Approvals,
    Profile,
    Cvs,
    Integrations,
    Agent,
    History,
    Onboarding,
    Connection,
}

impl DashboardPage {
    const ALL: [DashboardPage; 10] = [
        DashboardPage::Overview,
        DashboardPage::Applications,
        DashboardPage::Approvals,
        DashboardPage::Profile,
        DashboardPage::Cvs,
        DashboardPage::Integrations,
        DashboardPage::Agent,
        DashboardPage::History,
        DashboardPage::Onboarding,
        DashboardPage::Connection,
    ];

    fn label(self) -> &'static str {
        match self {
            DashboardPage::Overview => "Overview",
            DashboardPage::Applications => "Applications",
            DashboardPage::Approvals => "Approvals",
            DashboardPage::Profile => "Profile",
            DashboardPage::Cvs => "CVs",
            DashboardPage::Integrations => "Integrations",
            DashboardPage::Agent => "Agent",
            DashboardPage::History => "History",
            DashboardPage::Onboarding => "Onboarding",
            DashboardPage::Connection => "Connection",
        }
    }
}

/// Shell-side signals the dashboard raises; the shell reads them on its tick.
pub(crate) struct Signals {
    /// A page asked to open its own window (pre-M2: a Cell the shell polls).
    pub open_dashboard: std::cell::Cell<Option<DashboardPage>>,
    /// The last answer of the background key check, so a page starts from it.
    pub key_known: std::cell::Cell<Option<bool>>,
    /// Where the SQLite lives; threads open their own Store here (Store isn't Send).
    pub db_path: std::path::PathBuf,
}

/// Where the model key comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum KeySource {
    Keychain,
    Env,
    None,
}

/// Which source holds a key (Keychain first, then the environment). Only the source leaves; the
/// key itself is dropped here. A Keychain error counts as no key and logs only its status code.
pub(crate) fn key_source() -> KeySource {
    // A token session (env or file) never touches the legacy keychain — reading
    // it would pop a macOS prompt on unsigned dev binaries.
    if std::env::var("CAREER_ISLAND_TOKEN").is_ok() || std::env::var("CAREER_ISLAND_DEMO").is_ok() {
        return KeySource::Env;
    }
    match keychain::load() {
        Ok(Some(_)) => return KeySource::Keychain,
        Ok(None) => {}
        Err(e) => eprintln!("dashboard: {e}"),
    }
    if key_from_env().is_some() {
        KeySource::Env
    } else {
        KeySource::None
    }
}

/// Seconds since the epoch, for file names and timestamps.
pub fn now_secs() -> i64 {
    match std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH) {
        Ok(d) => d.as_secs() as i64,
        Err(e) => {
            eprintln!("clock is before 1970: {e}");
            0
        }
    }
}

/// The page to show when `asked` for it: always the one asked for.
pub fn next_page(_current: Option<DashboardPage>, asked: DashboardPage) -> DashboardPage {
    asked
}

/// Dev only (debug builds): `CAREER_ISLAND_OPEN_PAGE=profile|cvs|connection` opens the window
/// at start-up.
pub fn dev_page() -> Option<DashboardPage> {
    if !cfg!(debug_assertions) {
        return None;
    }
    match std::env::var("CAREER_ISLAND_OPEN_PAGE").ok()?.as_str() {
        "profile" => Some(DashboardPage::Profile),
        "cvs" => Some(DashboardPage::Cvs),
        "connection" => Some(DashboardPage::Connection),
        "overview" => Some(DashboardPage::Overview),
        "applications" => Some(DashboardPage::Applications),
        "approvals" => Some(DashboardPage::Approvals),
        "integrations" => Some(DashboardPage::Integrations),
        "agent" => Some(DashboardPage::Agent),
        "history" => Some(DashboardPage::History),
        "onboarding" => Some(DashboardPage::Onboarding),
        _ => None,
    }
}

struct OpenWindow(WindowHandle<DashboardWindow>);
impl Global for OpenWindow {}

pub struct DashboardWindow {
    page: DashboardPage,
    connection: Entity<ConnectionPage>,
    profile: Entity<ProfilePage>,
    cvs: Entity<CvsPage>,
    overview: Entity<server_page::ServerPage>,
    applications: Entity<server_page::ServerPage>,
    approvals: Entity<server_page::ServerPage>,
    integrations: Entity<server_page::ServerPage>,
    agent: Entity<server_page::ServerPage>,
    history: Entity<server_page::ServerPage>,
    onboarding: Entity<onboarding::OnboardingPage>,
    font: SharedString,
}

/// Opens the dashboard window on `page`, or focuses the open one and switches its page.
/// Must run on the main thread. Closing the window does not quit the app.
pub fn open_or_focus(
    cx: &mut App,
    page: DashboardPage,
    store: Rc<Store>,
    signals: Rc<Signals>,
) -> Result<WindowHandle<DashboardWindow>, String> {
    if let Some(OpenWindow(handle)) = cx.try_global::<OpenWindow>() {
        let handle = *handle;
        let shown = handle.update(cx, |w, window, cx| {
            w.show(next_page(Some(w.page), page), cx);
            window.activate_window();
        });
        // Err: the window was closed since; open a new one below.
        if shown.is_ok() {
            cx.activate(true);
            return Ok(handle);
        }
    }
    let font = font_name(cx);
    let opened = cx
        .open_window(
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Career Island".into()),
                    ..Default::default()
                }),
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(860.), px(560.)),
                    cx,
                ))),
                kind: WindowKind::Normal,
                focus: true,
                ..Default::default()
            },
            move |window, cx| {
                let profile =
                    cx.new(|cx| ProfilePage::new(store.clone(), signals.clone(), font.clone(), cx));
                let cvs = cx.new(|cx| {
                    CvsPage::new(store.clone(), signals.clone(), font.clone(), window, cx)
                });
                let connection = cx.new(|cx| ConnectionPage::new(store.clone(), signals.clone(), font.clone(), cx));
                let mk = |kind: server_page::ServerPageKind, cx: &mut App| {
                    let store = store.clone();
                    cx.new(|cx| server_page::ServerPage::new(kind, signals.clone(), font.clone(), store, cx))
                };
                let overview = mk(server_page::ServerPageKind::Overview, cx);
                let applications = mk(server_page::ServerPageKind::Applications, cx);
                let approvals = mk(server_page::ServerPageKind::Approvals, cx);
                let integrations = mk(server_page::ServerPageKind::Integrations, cx);
                let agent = mk(server_page::ServerPageKind::Agent, cx);
                let history = mk(server_page::ServerPageKind::History, cx);
                let onboarding = cx.new(|cx| onboarding::OnboardingPage::new(store.clone(), signals.clone(), font.clone(), cx));
                cx.new(|_| DashboardWindow {
                    page,
                    connection,
                    profile,
                    cvs,
                    overview,
                    applications,
                    approvals,
                    integrations,
                    agent,
                    history,
                    onboarding,
                    font,
                })
            },
        )
        .map_err(|e| e.to_string())?;
    cx.activate(true);
    // A failed activate leaves the window open but behind; the window itself is fine.
    let _ = opened.update(cx, |_, window, _| window.activate_window());
    cx.set_global(OpenWindow(opened));
    Ok(opened)
}

impl DashboardWindow {
    /// Switches to `page` and has it re-read what other pages may have changed.
    fn show(&mut self, page: DashboardPage, cx: &mut Context<Self>) {
        self.page = page;
        match page {
            DashboardPage::Profile => self.profile.update(cx, |p, cx| p.shown(cx)),
            DashboardPage::Cvs => self.cvs.update(cx, |p, cx| p.shown(cx)),
            DashboardPage::Overview => self.overview.update(cx, |p, cx| p.shown(cx)),
            DashboardPage::Applications => self.applications.update(cx, |p, cx| p.shown(cx)),
            DashboardPage::Approvals => self.approvals.update(cx, |p, cx| p.shown(cx)),
            DashboardPage::Integrations => self.integrations.update(cx, |p, cx| p.shown(cx)),
            DashboardPage::Agent => self.agent.update(cx, |p, cx| p.shown(cx)),
            DashboardPage::History => self.history.update(cx, |p, cx| p.shown(cx)),
            DashboardPage::Onboarding => self.onboarding.update(cx, |p, cx| p.shown(cx)),
            DashboardPage::Connection => {}
        }
        cx.notify();
    }
}

impl Render for DashboardWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let menu = DashboardPage::ALL.into_iter().map(|page| {
            let on = page == self.page;
            div()
                .id(page.label())
                .px(px(12.))
                .py(px(8.))
                .rounded(px(10.))
                .text_size(px(13.))
                .when(on, |d| d.bg(rgb(theme::CHIP)).text_color(rgb(0xffffff)))
                .when(!on, |d| d.text_color(rgb(theme::MUTED)))
                .child(page.label())
                .on_click(cx.listener(move |this, _, _, cx| this.show(page, cx)))
        });
        let body = match self.page {
            DashboardPage::Profile => self.profile.clone().into_any_element(),
            DashboardPage::Connection => self.connection.clone().into_any_element(),
            DashboardPage::Overview => self.overview.clone().into_any_element(),
            DashboardPage::Applications => self.applications.clone().into_any_element(),
            DashboardPage::Approvals => self.approvals.clone().into_any_element(),
            DashboardPage::Integrations => self.integrations.clone().into_any_element(),
            DashboardPage::Agent => self.agent.clone().into_any_element(),
            DashboardPage::History => self.history.clone().into_any_element(),
            DashboardPage::Onboarding => self.onboarding.clone().into_any_element(),
            DashboardPage::Cvs => self.cvs.clone().into_any_element(),
        };
        div()
            .size_full()
            .flex()
            .bg(rgb(theme::BG))
            .font_family(self.font.clone())
            .text_color(rgb(theme::TEXT))
            .child(
                div()
                    .w(px(180.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .p(px(12.))
                    .border_r_1()
                    .border_color(rgb(theme::DIVIDER))
                    .children(menu),
            )
            .child(div().flex_1().min_w_0().child(body))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_page_always_shows_the_page_asked_for() {
        use DashboardPage::*;
        assert_eq!(next_page(None, Profile), Profile);
        assert_eq!(next_page(None, Connection), Connection);
        assert_eq!(next_page(Some(Cvs), Connection), Connection);
        assert_eq!(next_page(Some(Cvs), Profile), Profile);
        assert_eq!(next_page(Some(Connection), Cvs), Cvs);
    }
}
