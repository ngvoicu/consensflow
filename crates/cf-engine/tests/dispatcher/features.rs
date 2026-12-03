//! A feature a coordinator holds: its window's words are never its result, whatever the
//! window does.

use cf_engine::testing::Context;
use cf_ledger::NewFeature;

#[test]
fn a_coordinators_window_that_exits_with_a_feature_at_work_gives_no_result() {
    let context = Context::new();
    let project = context.with_staff(&["zeus"]);
    context.pass().unwrap();
    let feature = context
        .ledger
        .borrow_mut()
        .open_feature(
            project.id,
            &NewFeature {
                owner: "chief".to_owned(),
                requester: "chief".to_owned(),
                brief: "Resume".to_owned(),
                // The kit's project is no repository: its features have no copy.
                no_copy_because: Some(
                    "the project's folder is no git repository's root".to_owned(),
                ),
                ..NewFeature::default()
            },
        )
        .expect("opened")
        .number;
    // Finished and sent back: a message now stands before the window's answer, which a
    // collector would take as the result.
    let chief = context.id(project.id, "chief");
    context
        .ledger
        .borrow_mut()
        .record_result_by(project.id, feature, chief, "Built.")
        .expect("finished");
    context
        .ledger
        .borrow_mut()
        .reopen_task(project.id, feature, "human", "The draft is lost")
        .expect("sent back");
    context.pass().unwrap();
    context.pass().unwrap();
    assert_eq!(context.task(project.id, feature).task.state, "working");
    context
        .adapter
        .answer("chief", "Ordinary words to the person.");
    context.host.exits_showing(Some(0), None, Some(&["done"]));
    context.exit("chief");

    let thread = context.task(project.id, feature);
    assert_eq!(thread.task.state, "working");
    assert_eq!(
        thread
            .messages
            .iter()
            .filter(|message| message.kind == "result")
            .count(),
        1,
        "{:?}",
        thread.messages
    );
    // The ledger refuses such a collection: it is not even tried.
    assert_eq!(*context.log.failures.borrow(), Vec::<String>::new());
}
