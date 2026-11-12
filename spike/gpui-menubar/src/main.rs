// THROWAWAY SPIKE. Question: can GPUI show a hover popover under a menu bar icon, with an animation?
use gpui::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::Duration;
use tray_icon::{Icon, TrayIconBuilder, TrayIconEvent};

struct Popover {
    hovered: Arc<AtomicBool>,
}

impl Render for Popover {
    fn render(&mut self, _w: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let flag = self.hovered.clone();
        div()
            .id("pop")
            .on_hover(move |h, _, _| { println!("popover hover = {h}"); flag.store(*h, Ordering::SeqCst) })
            .size_full()
            .bg(rgb(0x050506))
            .border_1()
            .border_color(rgba(0xffffff1a))
            .rounded(px(24.))
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .text_color(rgb(0xf4f4f5))
            .child(div().text_size(px(20.)).child("Needs you"))
            .child(div().text_color(rgb(0xff9a3c)).child("Northwind Labs: expected salary?"))
            .child(
                div()
                    .mt(px(8.))
                    .px(px(14.))
                    .py(px(8.))
                    .rounded(px(999.))
                    .bg(rgb(0xff9a3c))
                    .text_color(rgb(0x1a0f05))
                    .child("Send")
                    .with_animation(
                        "pulse",
                        Animation::new(Duration::from_millis(1400)).repeat().with_easing(ease_in_out),
                        |el, t| el.opacity(0.55 + 0.45 * (1.0 - (2.0 * t - 1.0).abs())),
                    ),
            )
    }
}

// GPUI gets no hover-leave for a non-key popup window, so read the global pointer (top-left origin, points).
fn pointer() -> Option<(f32, f32)> {
    use core_graphics::event::CGEvent;
    use core_graphics::event_source::{CGEventSource, CGEventSourceStateID};
    let src = CGEventSource::new(CGEventSourceStateID::HIDSystemState).ok()?;
    let p = CGEvent::new(src).ok()?.location();
    Some((p.x as f32, p.y as f32))
}

fn orange_icon() -> Icon {
    let (w, h) = (36u32, 36u32);
    let mut rgba = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h {
        for x in 0..w {
            let inside = (x as i32 - 18).pow(2) + (y as i32 - 18).pow(2) < 15 * 15;
            rgba.extend_from_slice(if inside { &[255, 154, 60, 255] } else { &[0, 0, 0, 0] });
        }
    }
    Icon::from_rgba(rgba, w, h).expect("icon")
}

fn main() {
    Application::new().run(|cx: &mut App| {
        let tray = TrayIconBuilder::new()
            .with_icon(orange_icon())
            .with_tooltip("spike")
            .build()
            .expect("tray");
        std::mem::forget(tray);

        let hovered = Arc::new(AtomicBool::new(false));
        cx.spawn(async move |cx| {
            let mut open: Option<AnyWindowHandle> = None;
            let mut outside_since: Option<std::time::Instant> = None;
            let mut zone: [f32; 4] = [0.0; 4]; // x0,y0,x1,y1 = icon + popover bounding box, points
            loop {
                cx.background_executor().timer(Duration::from_millis(30)).await;
                while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
                    println!("tray event: {:?}", ev);
                    match ev {
                        TrayIconEvent::Enter { rect, .. } => {
                            if open.is_none() {
                                let scale = 2.0_f32; // spike: tray rect is physical px; Retina = 2
                                let x = (rect.position.x as f32 + rect.size.width as f32 / 2.0) / scale - 180.0;
                                let y = (rect.position.y as f32 + rect.size.height as f32) / scale + 6.0;
                                zone = [x.min(rect.position.x as f32 / scale) - 4.0, 0.0, (x + 360.0).max((rect.position.x as f32 + rect.size.width as f32) / scale) + 4.0, y + 160.0 + 4.0];
                                let hov = hovered.clone();
                                let handle = cx
                                    .update(|cx| {
                                        cx.open_window(
                                            WindowOptions {
                                                titlebar: None,
                                                window_bounds: Some(WindowBounds::Windowed(Bounds {
                                                    origin: point(px(x), px(y)),
                                                    size: size(px(360.), px(160.)),
                                                })),
                                                kind: WindowKind::PopUp,
                                                focus: false,
                                                is_movable: false,
                                                window_background: WindowBackgroundAppearance::Transparent,
                                                ..Default::default()
                                            },
                                            |_, cx| cx.new(|_| Popover { hovered: hov }),
                                        )
                                    })
                                    .ok()
                                    .and_then(|r| r.ok());
                                println!("open window at ({x},{y}): {}", handle.is_some());
                                open = handle.map(Into::into);
                            }
                        }
                        _ => {}
                    }
                }
                if let (Some(h), Some((px_, py_))) = (open, pointer()) {
                    let inside = px_ >= zone[0] && px_ <= zone[2] && py_ >= zone[1] && py_ <= zone[3];
                    if inside {
                        outside_since = None;
                    } else {
                        let t = *outside_since.get_or_insert_with(std::time::Instant::now);
                        if t.elapsed() > Duration::from_millis(400) {
                            let _ = cx.update(|cx| h.update(cx, |_, w, _| w.remove_window()));
                            open = None;
                            outside_since = None;
                            println!("closed");
                        }
                    }
                }
            }
        })
        .detach();
    });
}
