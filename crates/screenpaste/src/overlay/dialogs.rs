//! The overlay's dialogs. Confirming a discard and picking a colour use the themed,
//! non-modal windows of `ui` (they answer outside every window handler); the save-as,
//! open-image and print dialogs are modal, so the overlay posts them to the app's command
//! handling ([`run_later`]), which shows them with no borrow held. Either way the answer
//! comes back to the overlay through [`with_overlay`] if it is still open.

use screenpaste_core::settings::loc;

use super::{CURRENT, Overlay};
use crate::app::{self, AppCommand};

/// What a confirmation asks before throwing work away.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Question {
    /// Leaving the capture (Esc).
    Discard,
    /// Discarding the region to frame again (right-click).
    Reselect,
    /// Replaying another snip (, / .).
    History,
}

impl Question {
    /// Title, message and the confirming button's label.
    fn texts(self) -> (String, String, String) {
        let keys = match self {
            Question::Discard => ("dlg.discardTitle", "dlg.discardMsg", "dlg.discardYes"),
            Question::Reselect => ("dlg.reselectTitle", "dlg.reselectMsg", "dlg.reselectYes"),
            Question::History => ("dlg.historyTitle", "dlg.historyMsg", "dlg.historyYes"),
        };
        (loc::t(keys.0), loc::t(keys.1), loc::t(keys.2))
    }
}

/// Run `f` on the open overlay; `None` when it has closed meanwhile (or is busy).
pub(super) fn with_overlay<R>(f: impl FnOnce(&mut Overlay) -> R) -> Option<R> {
    let rc = CURRENT.with(|c| c.borrow().upgrade())?;
    let mut o = rc.try_borrow_mut().ok()?;
    if o.closed {
        return None;
    }
    let r = f(&mut o);
    o.refresh();
    Some(r)
}

/// Run `task` from the app's command handling, where modal UI is safe.
pub(super) fn run_later(task: impl FnOnce() + 'static) {
    app::post(AppCommand::Run(Box::new(task)));
}

/// Ask `question` unless the user opted out of it ("don't ask again" is saved whatever the
/// answer), then run `yes` on the overlay.
pub(super) fn confirm_then(
    o: &mut Overlay,
    question: Question,
    yes: impl FnOnce(&mut Overlay) + 'static,
) {
    confirm(o, question, yes, |_| {});
}

/// [`confirm_then`], with `no` run when the user declines.
pub(super) fn confirm(
    o: &mut Overlay,
    question: Question,
    yes: impl FnOnce(&mut Overlay) + 'static,
    no: impl FnOnce(&mut Overlay) + 'static,
) {
    if !app::settings().confirm_discard_edits {
        yes(o);
        return;
    }
    let (title, message, confirm_label) = question.texts();
    let owner = o.hwnd;
    // The themed, non-modal confirmation; it saves "don't ask again" itself and answers
    // outside every window handler. Opened from the command handling: opening it disables
    // the overlay, which must hear that (lost capture, deactivation) with no borrow held.
    run_later(move || {
        crate::ui::confirm_discard::ask(
            crate::ui::confirm_discard::Request {
                title: Some(title),
                message: Some(message),
                confirm: Some(confirm_label),
                owner: Some(owner),
            },
            Box::new(move |discard| {
                if discard {
                    with_overlay(yes);
                } else {
                    with_overlay(no);
                }
            }),
        );
    });
}
