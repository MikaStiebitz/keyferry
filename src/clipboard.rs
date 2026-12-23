//! Puts one secret on the clipboard for a short time. The daemon writes it
//! itself, so no client ever holds the value.

use std::time::{Duration, Instant};

use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSPasteboard, NSPasteboardContentsOptions, NSPasteboardTypeString};
use objc2_foundation::{NSString, ns_string};

pub const LIFETIME: Duration = Duration::from_secs(30);

#[derive(Default)]
pub struct Clipboard {
    pending: Option<(isize, Instant)>,
}

fn with_board<T>(work: impl FnOnce(&NSPasteboard) -> T) -> T {
    autoreleasepool(|_| {
        // Tests must leave the user's clipboard alone.
        #[cfg(any(test, feature = "testing"))]
        let board = NSPasteboard::pasteboardWithName(ns_string!("dev.keyferry.testing"));
        #[cfg(not(any(test, feature = "testing")))]
        let board = NSPasteboard::generalPasteboard();
        work(&board)
    })
}

impl Clipboard {
    pub fn copy(&mut self, value: &str, lifetime: Duration) -> bool {
        with_board(|board| {
            // Not synced to the user's other devices through Universal Clipboard.
            let change = board
                .prepareForNewContentsWithOptions(NSPasteboardContentsOptions::CurrentHostOnly);
            // Clipboard managers skip entries that carry this type.
            board.setString_forType(ns_string!(""), ns_string!("org.nspasteboard.ConcealedType"));
            let copied = board.setString_forType(&NSString::from_str(value), unsafe {
                NSPasteboardTypeString
            });
            self.pending = Some((change, Instant::now() + lifetime));
            copied
        })
    }

    pub fn active(&self) -> bool {
        self.pending.is_some()
    }

    /// Clears the value once its time is up, unless something else was copied since.
    pub fn expire(&mut self, now: bool) {
        if let Some((change, at)) = self.pending
            && (now || Instant::now() >= at)
        {
            self.pending = None;
            with_board(|board| {
                if board.changeCount() == change {
                    board.clearContents();
                }
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn content() -> Option<String> {
        with_board(|board| {
            board
                .stringForType(unsafe { NSPasteboardTypeString })
                .map(|text| text.to_string())
        })
    }

    #[test]
    fn clears_only_its_own_value() {
        let mut clipboard = Clipboard::default();
        assert!(clipboard.copy("hidden-value", Duration::from_secs(60)));
        assert_eq!(content().as_deref(), Some("hidden-value"));
        clipboard.expire(false);
        assert_eq!(content().as_deref(), Some("hidden-value"));
        clipboard.expire(true);
        assert_eq!(content(), None);
        assert!(!clipboard.active());

        assert!(clipboard.copy("hidden-value", Duration::ZERO));
        with_board(|board| {
            board.clearContents();
            board.setString_forType(ns_string!("from the user"), unsafe {
                NSPasteboardTypeString
            });
        });
        clipboard.expire(false);
        assert_eq!(content().as_deref(), Some("from the user"));
    }
}
