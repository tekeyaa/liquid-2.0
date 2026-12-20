use luminary_module_api::{
    Cancellation, Descriptor, ExclusiveGroup, Module, ModuleError, ModuleId, ModuleResult,
    PLAYER, VPN, ZAPRET,
};
use luminary_module_host::{ModuleHost, RequestError, State};
use std::time::{Duration, Instant};

struct TestBackend {
    id: ModuleId,
    wait_for_cancel: bool,
    fail_start: bool,
    fail_stop_once: bool,
}

impl TestBackend {
    fn new(id: ModuleId) -> Self {
        Self {
            id,
            wait_for_cancel: false,
            fail_start: false,
            fail_stop_once: false,
        }
    }
}

impl Module for TestBackend {
    fn descriptor(&self) -> Descriptor {
        Descriptor {
            id: self.id,
            name: self.id.0,
            available: true,
            exclusive_group: if self.id == PLAYER {
                None
            } else {
                Some(ExclusiveGroup::Network)
            },
        }
    }

    fn start(&mut self, token: &Cancellation) -> ModuleResult {
        if self.wait_for_cancel {
            let deadline = Instant::now() + Duration::from_secs(3);
            while !token.is_cancelled() && Instant::now() < deadline {
                std::thread::sleep(Duration::from_millis(1));
            }
            return if token.is_cancelled() {
                Err(ModuleError::Cancelled)
            } else {
                Err(ModuleError::Failed("test cancellation timed out"))
            };
        }
        if self.fail_start {
            Err(ModuleError::Failed("start failed"))
        } else {
            Ok(())
        }
    }

    fn stop(&mut self) -> ModuleResult {
        if self.fail_stop_once {
            self.fail_stop_once = false;
            return Err(ModuleError::Failed("cleanup failed"));
        }
        Ok(())
    }
}

fn wait_for(host: &mut ModuleHost, id: ModuleId, expected: State) {
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        host.poll();
        let actual = host
            .snapshots()
            .find(|snapshot| snapshot.descriptor.id == id)
            .expect("registered module")
            .state;
        if actual == expected {
            return;
        }
        assert!(
            Instant::now() < deadline,
            "expected {expected:?}, got {actual:?}"
        );
        std::thread::sleep(Duration::from_millis(1));
    }
}

#[test]
fn network_conflict_and_independent_player() {
    let mut host = ModuleHost::default();
    for id in [VPN, PLAYER, ZAPRET] {
        host.register(TestBackend::new(id)).unwrap();
    }
    host.start(VPN).unwrap();
    assert_eq!(host.start(ZAPRET), Err(RequestError::Conflict(VPN)));
    host.start(PLAYER).unwrap();
    wait_for(&mut host, VPN, State::Running);
    wait_for(&mut host, PLAYER, State::Running);
    host.stop(VPN).unwrap();
    wait_for(&mut host, VPN, State::Stopped);
    host.start(ZAPRET).unwrap();
    wait_for(&mut host, ZAPRET, State::Running);
    assert!(host.begin_shutdown().is_empty());
    assert_eq!(host.start(VPN), Err(RequestError::ShuttingDown));
    wait_for(&mut host, PLAYER, State::Stopped);
    wait_for(&mut host, ZAPRET, State::Stopped);
    assert!(host.is_quiescent());
}

#[test]
fn cancel_pending_start_and_require_cleanup() {
    let mut host = ModuleHost::default();
    let mut backend = TestBackend::new(VPN);
    backend.wait_for_cancel = true;
    backend.fail_stop_once = true;
    host.register(backend).unwrap();
    host.register(TestBackend::new(ZAPRET)).unwrap();
    host.start(VPN).unwrap();
    host.stop(VPN).unwrap();
    wait_for(
        &mut host,
        VPN,
        State::Faulted(ModuleError::Failed("cleanup failed")),
    );
    assert_eq!(host.start(ZAPRET), Err(RequestError::Conflict(VPN)));
    host.stop(VPN).unwrap();
    wait_for(&mut host, VPN, State::Stopped);
    assert!(host.is_quiescent());
}

#[test]
fn failed_start_blocks_conflicting_module_until_cleanup() {
    let mut host = ModuleHost::default();
    let mut backend = TestBackend::new(VPN);
    backend.fail_start = true;
    host.register(backend).unwrap();
    host.register(TestBackend::new(ZAPRET)).unwrap();
    host.start(VPN).unwrap();
    wait_for(
        &mut host,
        VPN,
        State::Faulted(ModuleError::Failed("start failed")),
    );
    assert_eq!(host.start(ZAPRET), Err(RequestError::Conflict(VPN)));
    host.stop(VPN).unwrap();
    wait_for(&mut host, VPN, State::Stopped);
    host.start(ZAPRET).unwrap();
    wait_for(&mut host, ZAPRET, State::Running);
    assert!(host.begin_shutdown().is_empty());
    wait_for(&mut host, ZAPRET, State::Stopped);
}

#[test]
fn duplicate_and_unknown_ids_are_rejected() {
    let mut host = ModuleHost::default();
    host.register(TestBackend::new(VPN)).unwrap();
    assert_eq!(
        host.register(TestBackend::new(VPN)),
        Err(RequestError::DuplicateModule)
    );
    assert_eq!(host.start(PLAYER), Err(RequestError::UnknownModule));
}
