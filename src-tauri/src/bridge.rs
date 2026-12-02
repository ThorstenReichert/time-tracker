//! Turns what tt-app reports as changed into UI events (spec §2 "State sync"). tt-app calls
//! its subscribers under its lock, so the subscriber only sends on a channel; this thread
//! does the rest outside the lock, where reading the app again is safe.

use std::sync::mpsc::Receiver;

use tauri::{AppHandle, Emitter};
use tt_app::Changes;

/// Something changed; windows reload what they show.
pub const DATA_CHANGED: &str = "data-changed";
/// The running timer started, stopped or changed.
pub const TIMER_CHANGED: &str = "timer-changed";
/// A tray menu action failed; the payload is the message. Sent to the main window.
pub const ACTION_FAILED: &str = "action-failed";

pub fn start(app: AppHandle, changes: Receiver<Changes>) {
    std::thread::Builder::new()
        .name("event-bridge".into())
        .spawn(move || {
            for changed in changes {
                let _ = app.emit(DATA_CHANGED, ());
                if touches_timer(&changed) {
                    let _ = app.emit(TIMER_CHANGED, ());
                }
                if changed.settings {
                    // R6: a new hotkey replaces the old one at once.
                    crate::hotkey::reregister(&app);
                }
                // Any change can touch the tray menu (recents, names, the recents count).
                crate::tray::nudge(&app);
            }
        })
        .expect("spawn the event bridge");
}

/// Entries can start, stop or change the running one; a catalog change can rename the
/// running combo's label.
fn touches_timer(changed: &Changes) -> bool {
    changed.entries || changed.catalog
}

#[cfg(test)]
mod tests {
    use super::touches_timer;
    use tt_app::Changes;

    #[test]
    fn the_timer_follows_entries_and_the_catalog_but_not_settings() {
        let changes = |entries, catalog, settings| Changes {
            entries,
            catalog,
            settings,
        };
        assert!(touches_timer(&changes(true, false, false)));
        assert!(touches_timer(&changes(false, true, false)));
        assert!(!touches_timer(&changes(false, false, true)));
        assert!(!touches_timer(&Changes::default()));
    }
}
