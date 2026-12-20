//! Non-blocking control plane for native, trusted modules.
#![forbid(unsafe_code)]

use luminary_module_api::{
    Cancellation, Descriptor, Module, ModuleError, ModuleId, ModuleResult,
};
use std::{
    collections::BTreeMap,
    sync::mpsc::{self, Receiver, SyncSender, TryRecvError},
    thread,
};

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum State {
    Unavailable,
    Stopped,
    Starting,
    Running,
    Stopping,
    /// Cleanup is uncertain; a conflicting module cannot start.
    Faulted(ModuleError),
    WorkerLost,
}

impl State {
    fn reserves_resources(self) -> bool {
        !matches!(self, Self::Unavailable | Self::Stopped)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Snapshot {
    pub descriptor: Descriptor,
    pub state: State,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum RequestError {
    UnknownModule,
    DuplicateModule,
    Unavailable,
    InvalidState(State),
    Conflict(ModuleId),
    WorkerLost,
    SpawnFailed,
    ShuttingDown,
}

enum Command {
    Start(Cancellation),
    Stop,
}

enum Event {
    Started(ModuleResult),
    Stopped(ModuleResult),
}

struct Entry {
    snapshot: Snapshot,
    tx: SyncSender<Command>,
    rx: Receiver<Event>,
    cancellation: Option<Cancellation>,
    stop_after_start: bool,
}

impl Entry {
    fn send(&mut self, command: Command) -> Result<(), RequestError> {
        if self.tx.try_send(command).is_err() {
            self.snapshot.state = State::WorkerLost;
            return Err(RequestError::WorkerLost);
        }
        Ok(())
    }

    fn request_stop(&mut self) -> Result<(), RequestError> {
        self.send(Command::Stop)?;
        self.snapshot.state = State::Stopping;
        Ok(())
    }

    fn poll(&mut self) {
        loop {
            match self.rx.try_recv() {
                Ok(Event::Started(result)) => {
                    self.cancellation = None;
                    if self.stop_after_start {
                        self.stop_after_start = false;
                        // A cancelled start may still have allocated resources.
                        // Always invoke stop, including when start returned Err.
                        let _ = self.request_stop();
                    } else {
                        self.snapshot.state = match result {
                            Ok(()) => State::Running,
                            Err(error) => State::Faulted(error),
                        };
                    }
                }
                Ok(Event::Stopped(result)) => {
                    self.snapshot.state = match result {
                        Ok(()) => State::Stopped,
                        Err(error) => State::Faulted(error),
                    };
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    self.snapshot.state = State::WorkerLost;
                    break;
                }
            }
        }
    }
}

#[derive(Default)]
pub struct ModuleHost {
    entries: BTreeMap<ModuleId, Entry>,
    shutting_down: bool,
}

impl ModuleHost {
    /// Call from trusted browser code during setup, not from web page scripts.
    pub fn register(&mut self, mut backend: impl Module) -> Result<(), RequestError> {
        if self.shutting_down {
            return Err(RequestError::ShuttingDown);
        }
        let descriptor = backend.descriptor();
        if self.entries.contains_key(&descriptor.id) {
            return Err(RequestError::DuplicateModule);
        }
        let (tx, commands) = mpsc::sync_channel(1);
        let (events, rx) = mpsc::channel();
        let _worker = thread::Builder::new()
            .name(descriptor.id.0.to_owned())
            .spawn(move || {
                let mut dirty = false;
                while let Ok(command) = commands.recv() {
                    let event = match command {
                        Command::Start(cancellation) => {
                            dirty = true;
                            Event::Started(backend.start(&cancellation))
                        }
                        Command::Stop => {
                            let result = backend.stop();
                            dirty = result.is_err();
                            Event::Stopped(result)
                        }
                    };
                    if events.send(event).is_err() {
                        break;
                    }
                }
                // Best effort on unexpected host drop; explicit shutdown is
                // necessary to observe cleanup and avoid exiting prematurely.
                if dirty {
                    let _ = backend.stop();
                }
            })
            .map_err(|_| RequestError::SpawnFailed)?;
        let state = if descriptor.available {
            State::Stopped
        } else {
            State::Unavailable
        };
        self.entries.insert(
            descriptor.id,
            Entry {
                snapshot: Snapshot { descriptor, state },
                tx,
                rx,
                cancellation: None,
                stop_after_start: false,
            },
        );
        Ok(())
    }

    /// Non-blocking; call on native UI ticks, including while shutting down.
    pub fn poll(&mut self) {
        for entry in self.entries.values_mut() {
            entry.poll();
        }
    }

    pub fn snapshots(&self) -> impl Iterator<Item = Snapshot> + '_ {
        self.entries.values().map(|entry| entry.snapshot)
    }

    pub fn start(&mut self, id: ModuleId) -> Result<(), RequestError> {
        if self.shutting_down {
            return Err(RequestError::ShuttingDown);
        }
        self.poll();
        let entry = self.entries.get(&id).ok_or(RequestError::UnknownModule)?;
        match entry.snapshot.state {
            State::Unavailable => return Err(RequestError::Unavailable),
            State::Stopped => {}
            other => return Err(RequestError::InvalidState(other)),
        }
        if let Some(group) = entry.snapshot.descriptor.exclusive_group {
            for (other_id, other) in &self.entries {
                if *other_id != id
                    && other.snapshot.descriptor.exclusive_group == Some(group)
                    && other.snapshot.state.reserves_resources()
                {
                    return Err(RequestError::Conflict(*other_id));
                }
            }
        }
        let entry = self.entries.get_mut(&id).ok_or(RequestError::UnknownModule)?;
        let cancellation = Cancellation::default();
        entry.send(Command::Start(cancellation.clone()))?;
        entry.cancellation = Some(cancellation);
        entry.snapshot.state = State::Starting;
        Ok(())
    }

    pub fn stop(&mut self, id: ModuleId) -> Result<(), RequestError> {
        self.poll();
        let entry = self.entries.get_mut(&id).ok_or(RequestError::UnknownModule)?;
        match entry.snapshot.state {
            State::Stopped | State::Stopping | State::Unavailable => Ok(()),
            State::Starting => {
                if let Some(token) = &entry.cancellation {
                    token.cancel();
                }
                entry.stop_after_start = true;
                entry.snapshot.state = State::Stopping;
                Ok(())
            }
            State::Running | State::Faulted(_) => entry.request_stop(),
            State::WorkerLost => Err(RequestError::WorkerLost),
        }
    }

    /// Initiate cleanup; does not block the UI. Inspect snapshots for failures.
    pub fn begin_shutdown(&mut self) -> Vec<(ModuleId, RequestError)> {
        self.shutting_down = true;
        self.poll();
        let ids: Vec<_> = self.entries.keys().copied().collect();
        ids.into_iter()
            .filter_map(|id| self.stop(id).err().map(|error| (id, error)))
            .collect()
    }

    /// True only when every module has confirmed no active resources.
    pub fn is_quiescent(&self) -> bool {
        self.entries
            .values()
            .all(|entry| !entry.snapshot.state.reserves_resources())
    }
}

impl Drop for ModuleHost {
    fn drop(&mut self) {
        for entry in self.entries.values() {
            if let Some(token) = &entry.cancellation {
                token.cancel();
            }
        }
        // Dropping senders requests worker cleanup. Never join on the UI thread.
    }
}
