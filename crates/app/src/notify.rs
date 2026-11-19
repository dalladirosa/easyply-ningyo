//! Local notifications through UNUserNotificationCenter. Demo mode only logs; delivery needs
//! the signed app bundle (scripts/run-dev.sh), so every failure degrades to a log line.

use crate::island::{Notice, Priority};

/// Deliver one notification. Returns false (and logs) when delivery is unavailable, e.g. an
/// unsigned dev run — callers treat it as fire-and-forget.
pub fn notify(notice: &Notice) -> bool {
    #[cfg(target_os = "macos")]
    {
        match deliver_macos(notice) {
            Ok(()) => return true,
            Err(e) => {
                eprintln!("notify: cannot deliver {}: {e}", notice.id);
                return false;
            }
        }
    }
    #[allow(unreachable_code)]
    {
        eprintln!(
            "notify: {}: {} — {}",
            notice.category, notice.title, notice.body
        );
        false
    }
}

#[cfg(target_os = "macos")]
fn deliver_macos(notice: &Notice) -> Result<(), String> {
    use block2::RcBlock;
    use objc2_foundation::{NSDictionary, NSError, NSString};
    use objc2_user_notifications::{
        UNAuthorizationOptions, UNMutableNotificationContent, UNNotificationRequest,
        UNNotificationSound, UNTimeIntervalNotificationTrigger, UNUserNotificationCenter,
    };
    use std::sync::mpsc;

    let center = UNUserNotificationCenter::currentNotificationCenter();

    // Request permission once per run; the ask only shows in a signed bundle.
    static ASKED: std::sync::OnceLock<()> = std::sync::OnceLock::new();
    ASKED.get_or_init(|| {
        let options = UNAuthorizationOptions::Alert | UNAuthorizationOptions::Sound;
        let block = RcBlock::new(
            |_granted: objc2::runtime::Bool, _error: *mut NSError| {},
        );
        center.requestAuthorizationWithOptions_completionHandler(options, &block);
    });

    let content = UNMutableNotificationContent::new();
    content.setTitle(&NSString::from_str(&notice.title));
    content.setBody(&NSString::from_str(&notice.body));
    content.setSound(Some(&UNNotificationSound::defaultSound()));

    if let Some(link) = &notice.link {
        let key = NSString::from_str("link");
        let value = NSString::from_str(link);
        let dict = objc2_foundation::NSDictionary::from_slices(&[&*key], &[&*value]);
        // `userInfo` is typed AnyObject→AnyObject; NSString entries are layout-identical,
        // so cast the dict rather than upcast each entry.
        let dict: &NSDictionary = unsafe {
            &*(&*dict as *const NSDictionary<NSString, NSString> as *const NSDictionary)
        };
        unsafe { content.setUserInfo(dict) };
    }

    let identifier = NSString::from_str(&notice.id);
    let trigger = if notice.priority == Priority::Critical {
        // Critical: re-present after a minute if unseen (approximate; the spec wants it not
        // to vanish — a 60s reminder does that without a persistent banner).
        Some(
            UNTimeIntervalNotificationTrigger::triggerWithTimeInterval_repeats(60.0, true)
                .into_super(),
        )
    } else {
        None
    };
    let request = UNNotificationRequest::requestWithIdentifier_content_trigger(
        &identifier,
        &content,
        trigger.as_deref(),
    );

    let (tx, rx) = mpsc::channel::<Option<String>>();
    let block = RcBlock::new(move |error: *mut NSError| {
        let msg = unsafe { error.as_ref() }
            .map(|e| e.localizedDescription().to_string());
        let _ = tx.send(msg);
    });
    center.addNotificationRequest_withCompletionHandler(&request, Some(&block));
    match rx.recv_timeout(std::time::Duration::from_secs(5)) {
        Ok(Some(e)) => Err(e),
        Ok(None) => Ok(()),
        Err(_) => Err("delivery callback never ran".into()),
    }
}
