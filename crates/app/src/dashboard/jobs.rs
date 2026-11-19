//! Background work for a view: slow calls (Keychain, network) never run on the main thread.

use gpui::Context;

/// Runs `work` on the background executor, then `done` on the main thread with its result.
/// If the view is gone by then (its window closed), the result is dropped quietly.
pub fn run<V: 'static, T: Send + 'static>(
    cx: &mut Context<V>,
    work: impl FnOnce() -> T + Send + 'static,
    done: impl FnOnce(&mut V, T, &mut Context<V>) + 'static,
) {
    let task = cx.background_executor().spawn(async move { work() });
    cx.spawn(async move |view, cx| {
        let result = task.await;
        // Err means the view was dropped; there is nobody to tell.
        let _ = view.update(cx, |v, cx| done(v, result, cx));
    })
    .detach();
}
