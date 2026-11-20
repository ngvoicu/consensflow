use super::*;

#[test]
fn an_agy_record_reads_as_unknown_never_as_rest() {
    let mut reader = reader("c1", &Env::from_vars([("HOME", "/h")]));
    let reading = reader.look(&Options::default(), 0);
    assert!(reading.read_failed());
    assert_eq!(reading.reason(), Some(NOT_READ));
}
