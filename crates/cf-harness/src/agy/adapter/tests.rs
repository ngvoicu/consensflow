use std::fs;
use std::path::Path;

use cf_base::env::Env;

use super::*;
use crate::testing::{finished, Fakes};

/// T-2606: agy opens another conversation on an id it does not know, and names it to no one
/// before its first message: a conversation agy kept no transcript of is never resumed (the
/// engine opens the window afresh), and one it kept is.
#[test]
fn a_conversation_agy_kept_no_transcript_of_is_not_resumed() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().to_str().unwrap();
    let env = Env::from_vars([("HOME", path), ("CONSENSFLOW_HOME", path)]);
    let fakes = Fakes::new(&env);
    let agy = AgyAdapter::new(&fakes.services(&env, Path::new("")));
    assert_eq!(finished(agy.resumable("c-1")), Some(false));
    let file = super::super::record::transcript_in(home.path(), "c-1");
    fs::create_dir_all(file.parent().unwrap()).unwrap();
    fs::write(&file, "{\"step_index\":0,\"type\":\"USER_INPUT\"}\n").unwrap();
    assert_eq!(finished(agy.resumable("c-1")), Some(true));
    assert_eq!(finished(agy.resumable("c-2")), Some(false));
}

/// T-2648: agy's Control-U deletes one line of its box, and agy names no key that empties the
/// whole box: none is written into its windows.
#[test]
fn agy_names_no_key_that_empties_its_box() {
    let home = tempfile::tempdir().unwrap();
    let path = home.path().to_str().unwrap();
    let env = Env::from_vars([("HOME", path), ("CONSENSFLOW_HOME", path)]);
    let fakes = Fakes::new(&env);
    let agy = AgyAdapter::new(&fakes.services(&env, Path::new("")));
    assert_eq!(agy.input(), Input::Pasted { clear: None });
}
