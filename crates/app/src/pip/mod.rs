//! The Pip window: a normal window with a side menu (Profile, CVs, Connection).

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

use crate::popover::{font_name, theme, Signals};
use connection_page::ConnectionPage;
use cvs_page::CvsPage;
use gpui::{
    div, prelude::*, px, rgb, size, App, Bounds, Context, Entity, Global, IntoElement, Render,
    SharedString, TitlebarOptions, Window, WindowBounds, WindowHandle, WindowKind, WindowOptions,
};
use ningyo_core::Store;
use profile_page::ProfilePage;
use std::rc::Rc;

/// A page of the Pip window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PipPage {
    Profile,
    Cvs,
    Connection,
}

impl PipPage {
    const ALL: [PipPage; 3] = [PipPage::Profile, PipPage::Cvs, PipPage::Connection];

    fn label(self) -> &'static str {
        match self {
            PipPage::Profile => "Profile",
            PipPage::Cvs => "CVs",
            PipPage::Connection => "Connection",
        }
    }
}

/// The page to show when `asked` for it: always the one asked for.
pub fn next_page(_current: Option<PipPage>, asked: PipPage) -> PipPage {
    asked
}

/// Dev only (debug builds): `NINGYO_OPEN_PIP=profile|cvs|connection` opens the window at start-up.
pub fn dev_page() -> Option<PipPage> {
    if !cfg!(debug_assertions) {
        return None;
    }
    match std::env::var("NINGYO_OPEN_PIP").ok()?.as_str() {
        "profile" => Some(PipPage::Profile),
        "cvs" => Some(PipPage::Cvs),
        "connection" => Some(PipPage::Connection),
        _ => None,
    }
}

struct OpenWindow(WindowHandle<PipWindow>);
impl Global for OpenWindow {}

pub struct PipWindow {
    page: PipPage,
    connection: Entity<ConnectionPage>,
    profile: Entity<ProfilePage>,
    cvs: Entity<CvsPage>,
    font: SharedString,
}

/// Opens the Pip window on `page`, or focuses the open one and switches its page.
/// Must run on the main thread. Closing the window does not quit the app.
pub fn open_or_focus(
    cx: &mut App,
    page: PipPage,
    store: Rc<Store>,
    signals: Rc<Signals>,
) -> Result<WindowHandle<PipWindow>, String> {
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
                    title: Some("Pip".into()),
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
                let connection = cx.new(|cx| ConnectionPage::new(store, signals, font.clone(), cx));
                cx.new(|_| PipWindow {
                    page,
                    connection,
                    profile,
                    cvs,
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

impl PipWindow {
    /// Switches to `page` and has it re-read what other pages may have changed.
    fn show(&mut self, page: PipPage, cx: &mut Context<Self>) {
        self.page = page;
        match page {
            PipPage::Profile => self.profile.update(cx, |p, cx| p.shown(cx)),
            PipPage::Cvs => self.cvs.update(cx, |p, cx| p.shown(cx)),
            PipPage::Connection => {}
        }
        cx.notify();
    }
}

impl Render for PipWindow {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let menu = PipPage::ALL.into_iter().map(|page| {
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
            PipPage::Profile => self.profile.clone().into_any_element(),
            PipPage::Connection => self.connection.clone().into_any_element(),
            PipPage::Cvs => self.cvs.clone().into_any_element(),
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
        use PipPage::*;
        assert_eq!(next_page(None, Profile), Profile);
        assert_eq!(next_page(None, Connection), Connection);
        assert_eq!(next_page(Some(Cvs), Connection), Connection);
        assert_eq!(next_page(Some(Cvs), Profile), Profile);
        assert_eq!(next_page(Some(Connection), Cvs), Cvs);
    }
}
