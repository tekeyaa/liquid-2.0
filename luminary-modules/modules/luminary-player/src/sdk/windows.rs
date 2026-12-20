use crate::playback::mpv::Job;
use luminary_module_api::{Cancellation, ModuleError, ModuleResult};
use std::{
    io::Read,
    os::windows::process::CommandExt,
    path::PathBuf,
    process::{Child, Command, Stdio},
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

const START_TIMEOUT: Duration = Duration::from_secs(24);
const STOP_TIMEOUT: Duration = Duration::from_secs(3);

#[derive(Default)]
pub(super) struct ProcessBackend {
    executable: Option<PathBuf>,
    running: Option<Running>,
}

struct Running {
    child: Child,
    // Closing this handle also cleans up the process tree if the host exits.
    _job: Job,
}

impl ProcessBackend {
    pub(super) const fn empty() -> Self {
        Self { executable: None, running: None }
    }

    pub(super) fn discover() -> Self {
        let executable = std::env::current_exe().ok().and_then(|host| {
            let dir = host.parent()?;
            let player = dir.join("luminary-player.exe");
            let decoder = dir.join("mpv").join("mpv.exe");
            (player.is_file() && decoder.is_file()).then_some(player)
        });
        Self { executable, running: None }
    }

    pub(super) fn available(&self) -> bool { self.executable.is_some() }

    pub(super) fn start(&mut self, cancellation: &Cancellation) -> ModuleResult {
        let executable = self.executable.clone().ok_or(ModuleError::NotImplemented)?;
        if self.running.is_some() {
            return Err(ModuleError::Failed("Previous player process has not been stopped"));
        }
        if cancellation.is_cancelled() { return Err(ModuleError::Cancelled); }

        let job = Job::new().map_err(|_| ModuleError::Failed("Could not create player process job"))?;
        let mut child = Command::new(executable)
            .arg("--sdk-managed")
            .stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::null())
            .creation_flags(0x08000000)
            .spawn().map_err(|_| ModuleError::Failed("Could not launch the native player"))?;

        if job.assign(&child).is_err() {
            let _ = child.kill();
            // Retain the process if termination cannot be confirmed.
            self.running = Some(Running { child, _job: job });
            self.stop()?;
            return Err(ModuleError::Failed("Could not assign player to process job"));
        }
        self.running = Some(Running { child, _job: job });
        let result = self.await_ready(cancellation);
        if result.is_err() { self.stop()?; }
        result
    }

    fn await_ready(&mut self, cancellation: &Cancellation) -> ModuleResult {
        let running = self.running.as_mut().ok_or(ModuleError::Failed("Player process missing"))?;
        let mut stdout = running.child.stdout.take().ok_or(ModuleError::Failed("Player readiness pipe missing"))?;
        let (tx, rx) = mpsc::sync_channel(1);
        thread::spawn(move || {
            let mut byte = [0];
            let _ = tx.send(stdout.read_exact(&mut byte).map(|_| byte[0]));
        });
        let deadline = Instant::now() + START_TIMEOUT;
        loop {
            if cancellation.is_cancelled() { return Err(ModuleError::Cancelled); }
            if Instant::now() >= deadline { return Err(ModuleError::Failed("Player readiness timeout")); }
            if running.child.try_wait().map_err(|_| ModuleError::Failed("Could not inspect player process"))?.is_some() {
                return Err(ModuleError::Failed("Player exited before initialization"));
            }
            match rx.recv_timeout(Duration::from_millis(40)) {
                Ok(Ok(b'R')) if !cancellation.is_cancelled() => return Ok(()),
                Ok(Ok(b'R')) => return Err(ModuleError::Cancelled),
                Ok(_) | Err(mpsc::RecvTimeoutError::Disconnected) => return Err(ModuleError::Failed("Player or decoder failed initialization")),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
            }
        }
    }

    pub(super) fn stop(&mut self) -> ModuleResult {
        let Some(running) = self.running.as_mut() else { return Ok(()); };
        // Closing stdin asks the UI to close normally. No potentially blocking write.
        drop(running.child.stdin.take());
        if !wait_exit(&mut running.child, STOP_TIMEOUT)? {
            running.child.kill().map_err(|_| ModuleError::Failed("Could not terminate player"))?;
            if !wait_exit(&mut running.child, STOP_TIMEOUT)? {
                return Err(ModuleError::Failed("Player process did not stop"));
            }
        }
        // The job handle is dropped only once termination is confirmed.
        self.running = None;
        Ok(())
    }
}

fn wait_exit(child: &mut Child, budget: Duration) -> Result<bool, ModuleError> {
    let deadline = Instant::now() + budget;
    loop {
        if child.try_wait().map_err(|_| ModuleError::Failed("Could not inspect player process"))?.is_some() {
            return Ok(true);
        }
        if Instant::now() >= deadline { return Ok(false); }
        thread::sleep(Duration::from_millis(30));
    }
}
