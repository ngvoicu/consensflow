//! What the dispatcher's own shape must keep.

use std::rc::Rc;

use crate::testing::Context;
use crate::{SwitchTo, SwitchWhen};

#[test]
fn an_operations_work_is_small_where_it_is_made_its_steps_and_holds_on_the_heap() {
    // A step holds every wait below it: built inline and moved by value
    // through the hold, a pass's was 115 KB and filled a test's 2 MB stack.
    let context = Context::new();
    let project = context.with_staff(&["zeus"]);
    let dispatcher = Rc::clone(&context.dispatcher);
    let to = SwitchTo {
        harness: "claude-code".to_owned(),
        model: "apollo".to_owned(),
        effort: None,
        model_name: None,
    };
    let sizes = [
        ("pass", std::mem::size_of_val(&dispatcher.pass())),
        (
            "switch_chief",
            std::mem::size_of_val(&dispatcher.switch_chief(project.id, to, SwitchWhen::Now, false)),
        ),
        (
            "close_project",
            std::mem::size_of_val(&dispatcher.close_project(project.id)),
        ),
    ];
    for (operation, size) in sizes {
        assert!(size < 8 * 1024, "{operation}'s future is {size} bytes");
    }
}

#[test]
fn retirement_protects_a_kill_without_other_inflight_state() {
    let record = crate::record::Record::new(42);
    assert!(!super::Dispatcher::retirement_guarded(&record, None));
    record
        .window
        .borrow_mut()
        .killing
        .push(crate::windows::Killing {
            pane: cf_harness::contract::Pane {
                id: "old".to_owned(),
                generation: 1,
            },
            paused: None,
        });
    assert!(
        super::Dispatcher::retirement_guarded(&record, None),
        "a pending kill keeps this forgotten generation protected after its exit"
    );
    record.window.borrow_mut().killing.clear();
    assert!(
        !super::Dispatcher::retirement_guarded(&record, None),
        "settled generations no longer protect their session"
    );
}
