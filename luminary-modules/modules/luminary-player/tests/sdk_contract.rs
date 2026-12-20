use luminary_module_api::{PLAYER, ExclusiveGroup};
use luminary_module_host::{ModuleHost, State, RequestError};

#[test]
fn unavailable_player_is_not_a_running_placeholder() {
    let mut host = ModuleHost::default();
    host.register(luminary_player::Backend).unwrap();
    let snapshot = host.snapshots().next().unwrap();
    assert_eq!(snapshot.descriptor.id, PLAYER);
    assert_ne!(snapshot.descriptor.exclusive_group, Some(ExclusiveGroup::Network));
    assert_eq!(snapshot.state, State::Unavailable);
    assert_eq!(host.start(PLAYER), Err(RequestError::Unavailable));
    assert!(host.begin_shutdown().is_empty());
    assert!(host.is_quiescent());
}
