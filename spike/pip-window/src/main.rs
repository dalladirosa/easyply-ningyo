// THROWAWAY SPIKE. Question: next to a PopUp, can GPUI 0.2.2 open a normal focused window and native open/save panels?
// Driven by timers only (no clicks): the buttons call the same functions the timeline calls.
use gpui::*;
use std::time::Duration;

struct Pop;

impl Render for Pop {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .size_full()
            .bg(rgb(0x050506))
            .rounded(px(24.))
            .p(px(16.))
            .text_color(rgb(0xf4f4f5))
            .child("spike popover")
            .child(button("open", "Open Pip window", |_, cx| { open_pip(cx); }))
    }
}

struct Pip {
    focus: FocusHandle,
}

impl Render for Pip {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id("pip")
            .track_focus(&self.focus)
            .on_key_down(|ev: &KeyDownEvent, _, _| println!("pip key: {}", ev.keystroke.key))
            .size_full()
            .bg(rgb(0x111114))
            .text_color(rgb(0xf4f4f5))
            .p(px(24.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child("Pip window (spike)")
            .child(button("pick", "Choose CV", |_, cx| pick(cx)))
            .child(button("save", "Save CV", |_, cx| save(cx)))
    }
}

fn button(id: &'static str, label: &'static str, f: impl Fn(&mut Window, &mut App) + 'static) -> impl IntoElement {
    div()
        .id(id)
        .px(px(14.))
        .py(px(8.))
        .rounded(px(999.))
        .bg(rgb(0xff9a3c))
        .text_color(rgb(0x1a0f05))
        .child(label)
        .on_click(move |_, w, cx| f(w, cx))
}

fn open_pop(cx: &mut App) -> Option<AnyWindowHandle> {
    let r = cx.open_window(
        WindowOptions {
            titlebar: None,
            window_bounds: Some(WindowBounds::Windowed(Bounds {
                origin: point(px(900.), px(40.)),
                size: size(px(360.), px(160.)),
            })),
            kind: WindowKind::PopUp,
            focus: false,
            is_movable: false,
            window_background: WindowBackgroundAppearance::Transparent,
            ..Default::default()
        },
        |_, cx| cx.new(|_| Pop),
    );
    println!("popup opened: {}", r.is_ok());
    r.ok().map(Into::into)
}

fn open_pip(cx: &mut App) -> Option<AnyWindowHandle> {
    let r = cx.open_window(
        WindowOptions {
            titlebar: Some(TitlebarOptions { title: Some("Pip".into()), ..Default::default() }),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(None, size(px(860.), px(560.)), cx))),
            kind: WindowKind::Normal,
            focus: true,
            ..Default::default()
        },
        |window, cx| {
            let focus = cx.focus_handle();
            window.focus(&focus);
            cx.new(|_| Pip { focus })
        },
    );
    cx.activate(true);
    if let Ok(h) = &r {
        let _ = h.update(cx, |_, w, _| w.activate_window());
    }
    println!("pip window opened: {}", r.is_ok());
    r.ok().map(Into::into)
}

fn pick(cx: &mut App) {
    let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: None });
    cx.spawn(async move |_| match rx.await {
        Ok(Ok(p)) => println!("open panel returned a path: {}", p.is_some_and(|v| !v.is_empty())),
        other => println!("open panel failed: {}", other.is_err()),
    })
    .detach();
    println!("open panel requested");
}

fn save(cx: &mut App) {
    let dir = std::env::temp_dir();
    let rx = cx.prompt_for_new_path(&dir, Some("cv.pdf"));
    cx.spawn(async move |_| match rx.await {
        Ok(Ok(p)) => println!("save panel returned a path: {}", p.is_some()),
        other => println!("save panel failed: {}", other.is_err()),
    })
    .detach();
    println!("save panel requested");
}

fn main() {
    Application::new().run(|cx: &mut App| {
        cx.on_window_closed(|cx| println!("window closed; windows left: {}", cx.windows().len())).detach();
        cx.spawn(async move |cx| {
            let wait = |s: u64| cx.background_executor().timer(Duration::from_secs(s));
            wait(1).await;
            let pop = cx.update(open_pop).ok().flatten();
            wait(3).await;
            let pip = cx.update(open_pip).ok().flatten();
            wait(6).await; // driver posts a key and screenshots here
            let _ = cx.update(pick);
            wait(8).await; // driver screenshots, posts Escape
            let _ = cx.update(save);
            wait(8).await; // driver screenshots, posts Escape
            if let Some(h) = pip {
                let r = cx.update(|cx| h.update(cx, |_, w, _| w.remove_window()));
                println!("pip window removed: {}", r.is_ok());
            }
            wait(2).await;
            let _ = cx.update(|cx| {
                println!("alive after pip close; windows: {}; popup present: {}", cx.windows().len(),
                    pop.is_some_and(|p| cx.windows().contains(&p)))
            });
        })
        .detach();
    });
}
