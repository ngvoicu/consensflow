//! The engine's record of a participant, made the first time it is asked for
//! and forgotten when the participant leaves. Each part has one owner: the
//! window itself (`windows`), what is on its way into it (`deliveries`), what
//! its harness said of its quota (`scheduler`), what of its conversation is
//! copied (`transcripts`), a Switch chief waiting for the chief's turn to end
//! (`chief_switch`), what a held task waits on (`turn_end`) and a message no turn
//! began on (`never_began`); each module adds
//! to its part as it is ported. Who holds the participant now is its [`Hold`].
//! A part is borrowed for one reading or one change, never across a wait.

use std::cell::{Cell, RefCell};
use std::rc::Rc;

use crate::chief_switch::PendingSwitch;
use crate::deliveries::DeliveryPart;
use crate::dialogs::DialogWatch;
use crate::never_began::Unbegun;
use crate::privacy::PrivacyPart;
use crate::runtime::Hold;
use crate::scheduler::QuotaPart;
use crate::transcripts::Copied;
use crate::turn_end::HeldPart;
use crate::windows::WindowPart;

/// One participant's record.
pub(crate) struct Record {
    /// The participant's id in the ledger.
    pub(crate) id: i64,
    pub(crate) hold: Rc<Hold>,
    /// Exits still settling after they cleared the window; a pass must not retire it yet.
    pub(crate) exits: Cell<usize>,
    pub(crate) window: RefCell<WindowPart>,
    pub(crate) delivery: RefCell<DeliveryPart>,
    pub(crate) quota: RefCell<QuotaPart>,
    pub(crate) copied: RefCell<Option<Copied>>,
    pub(crate) pending_switch: RefCell<Option<PendingSwitch>>,
    /// What its task is held for while its turn's work runs in the background
    /// (`turn_end`).
    pub(crate) held: RefCell<HeldPart>,
    /// The latest message of its working task, where its record shows nothing after it
    /// (`never_began`).
    pub(crate) never_began: RefCell<Option<Unbegun>>,
    /// A relaunch of its window for a message it began no turn on, to be told once the
    /// window is opened again, as it opens (`stops`).
    pub(crate) relaunching: RefCell<Option<crate::stops::Relaunching>>,
    /// What the looks found of a dialog of its harness's that waits for a key (`dialogs`).
    pub(crate) dialog: RefCell<DialogWatch>,
    /// What a macOS privacy dialog raised in the app's name for a process of its window
    /// holds it for (`privacy`).
    pub(crate) privacy: RefCell<PrivacyPart>,
    /// Since when the passes have found it held by work of its own and gone on without its
    /// step, and whether the log said so (`steps`, T-2542).
    pub(crate) skipped: Cell<Option<(i64, bool)>>,
}

impl Record {
    /// A participant's record as it is made: no window, nothing on its way.
    pub(crate) fn new(id: i64) -> Rc<Self> {
        Rc::new(Self {
            id,
            hold: Rc::new(Hold::default()),
            exits: Cell::new(0),
            window: RefCell::new(WindowPart::default()),
            delivery: RefCell::new(DeliveryPart::default()),
            quota: RefCell::new(QuotaPart::default()),
            copied: RefCell::new(None),
            pending_switch: RefCell::new(None),
            held: RefCell::new(HeldPart::default()),
            never_began: RefCell::new(None),
            relaunching: RefCell::new(None),
            dialog: RefCell::new(DialogWatch::default()),
            privacy: RefCell::new(PrivacyPart::default()),
            skipped: Cell::new(None),
        })
    }
}

/// Keeps a record protected until an exit has settled, even if it is cancelled.
pub(crate) struct ExitGuard(Rc<Record>);

impl ExitGuard {
    pub(crate) fn new(record: &Rc<Record>) -> Self {
        record.exits.set(record.exits.get() + 1);
        Self(Rc::clone(record))
    }
}

impl Drop for ExitGuard {
    fn drop(&mut self) {
        self.0.exits.set(self.0.exits.get() - 1);
    }
}
