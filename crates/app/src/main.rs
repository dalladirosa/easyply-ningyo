// Not wired up until the event loop lands in a later task.
#[allow(dead_code)]
mod hover;
mod tray;
mod tray_icon_art;

use gpui::{App, Application};
use ningyo_core::IconState;
use std::time::Duration;

/// Dev only: `NINGYO_ICON_STATE=idle|working|needs|good` picks the initial icon.
fn initial_state() -> IconState {
    match std::env::var("NINGYO_ICON_STATE").as_deref() {
        Ok("working") => IconState::Working,
        Ok("needs") => IconState::NeedsYou(1),
        Ok("good") => IconState::GoodNews,
        _ => IconState::Idle,
    }
}

fn main() {
    Application::new().run(|cx: &mut App| {
        let state = initial_state();
        let tray = tray::build_tray(state);
        // The task owns the tray so it lives as long as the app.
        cx.spawn(async move |cx| {
            let mut frame = 0_u32;
            loop {
                cx.background_executor().timer(Duration::from_millis(100)).await;
                if matches!(state, IconState::Working | IconState::NeedsYou(_)) {
                    frame = frame.wrapping_add(1);
                    tray::set_state(&tray, state, frame);
                }
            }
        })
        .detach();
    });
}
