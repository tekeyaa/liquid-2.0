//! Run on Windows after placing the player executable and mpv beside this example.
use luminary_module_api::PLAYER;
use luminary_module_host::{ModuleHost, State};
use std::time::{Duration, Instant};

fn wait_for(host: &mut ModuleHost, expected: State) {
    let deadline = Instant::now() + Duration::from_secs(30);
    loop {
        host.poll();
        let state = host.snapshots().find(|s| s.descriptor.id == PLAYER).expect("player registered").state;
        if state == expected { return; }
        assert!(!matches!(state, State::Faulted(_) | State::WorkerLost), "SDK failure: {state:?}");
        assert!(Instant::now() < deadline, "SDK timed out: {state:?}");
        std::thread::sleep(Duration::from_millis(40));
    }
}

fn main() {
    let backend = luminary_player::Backend::discover();
    let mut host = ModuleHost::default();
    host.register(backend).expect("register player");
    let state = host.snapshots().next().expect("player registered").state;
    if state == State::Unavailable {
        eprintln!("SDK smoke requires Windows, luminary-player.exe and mpv/mpv.exe beside this example.");
        std::process::exit(2);
    }
    host.start(PLAYER).expect("start player");
    wait_for(&mut host, State::Running);
    println!("SDK Running confirmed: player and mpv IPC ready");
    host.stop(PLAYER).expect("stop player");
    wait_for(&mut host, State::Stopped);
    println!("SDK Stopped confirmed");
    host.start(PLAYER).expect("start for cancellation");
    host.stop(PLAYER).expect("cancel pending start");
    wait_for(&mut host, State::Stopped);
    println!("SDK cancellation confirmed");
    assert!(host.begin_shutdown().is_empty());
    assert!(host.is_quiescent());
}
