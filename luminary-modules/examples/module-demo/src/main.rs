use luminary_module_api::{PLAYER, VPN, ZAPRET};
use luminary_module_host::{ModuleHost, RequestError};

fn main() {
    let mut host = ModuleHost::default();
    host.register(luminary_vpn::Backend).expect("register VPN");
    host.register(luminary_player::Backend)
        .expect("register player");
    host.register(luminary_zapret::Backend)
        .expect("register Zapret");
    for snapshot in host.snapshots() {
        println!("{}: {:?}", snapshot.descriptor.id.0, snapshot.state);
    }
    for id in [VPN, PLAYER, ZAPRET] {
        assert_eq!(host.start(id), Err(RequestError::Unavailable));
    }
    assert!(host.begin_shutdown().is_empty());
    assert!(host.is_quiescent());
}
