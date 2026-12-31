use super::*;

// One test: the state is process-wide, and the order of the steps matters.
#[test]
fn h3_is_advertised_only_while_its_listener_is_up() {
    let _g = TEST_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    note_h3_stopped();
    assert_eq!(None, h3(), "nothing before the listener binds");

    note_h3_listening(8443);
    assert_eq!(Some("h3=\":8443\""), h3());

    note_h3_stopped();
    assert_eq!(None, h3(), "a closed listener isn't advertised");

    note_h3_listening(8443);
    assert_eq!(Some("h3=\":8443\""), h3(), "advertised again once it listens");
    note_h3_stopped();
}
