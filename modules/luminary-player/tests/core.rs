use luminary_player::{playback::{Event, Phase, PlayerState, Update}, queue::Queue};
use std::path::PathBuf;

#[test]
fn old_engine_events_cannot_change_current_session() {
    let mut s = PlayerState::default();
    let old = s.begin();
    let current = s.begin();
    assert!(!s.apply(Event { session: old, update: Update::Failed("old".into()) }));
    assert_eq!(s.phase, Phase::Loading);
    assert!(s.apply(Event { session: current, update: Update::Loaded }));
    assert_eq!(s.phase, Phase::Playing);
}
#[test]
fn close_during_load_rejects_late_event() {
    let mut s = PlayerState::default();
    let old = s.begin();
    s.stop();
    assert!(!s.apply(Event { session: old, update: Update::Loaded }));
    assert_eq!(s.phase, Phase::Idle);
}
#[test]
fn pause_before_loaded_and_bad_duration() {
    let mut s = PlayerState::default();
    let id = s.begin();
    for update in [Update::Paused(true), Update::Duration(Some(f64::NAN)), Update::Loaded] {
        s.apply(Event { session: id, update });
    }
    assert_eq!(s.phase, Phase::Paused);
    assert_eq!(s.duration, None);
}
#[test]
fn queue_navigation_and_identity() {
    let mut q = Queue::default();
    q.extend(["a", "b", "c"].map(PathBuf::from));
    assert_eq!(q.select(1), Some(PathBuf::from("b")));
    assert_eq!(q.adjacent(true), Some(2));
    assert!(q.move_item(1, 2));
    assert_eq!(q.active(), Some(2));
    assert!(q.remove(0));
    assert_eq!(q.active(), Some(1));
    assert_eq!(q.items()[1], PathBuf::from("b"));
    assert_eq!(q.adjacent(true), None);
    assert!(q.remove(1));
    assert_eq!(q.active(), None);
}
#[test]
fn error_is_terminal_for_session() {
    let mut s = PlayerState::default();
    let id = s.begin();
    s.apply(Event { session: id, update: Update::Failed("bad file".into()) });
    assert!(!s.apply(Event { session: id, update: Update::Loaded }));
    assert_eq!(s.phase, Phase::Error("bad file".into()));
}
