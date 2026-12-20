//! Windows mpv process adapter. IPC and file validation run off the UI thread.
use super::{Action, Event, PlaybackPort, SessionId, Update};
use crate::upscale::{RenderStats, RtxScale, Source, Size, MODEL_BYTES};
use serde_json::{json, Value};
use std::{
    fs::{File, OpenOptions},
    io::{BufRead, BufReader, Write},
    os::windows::{io::{AsRawHandle, FromRawHandle, OwnedHandle}, process::CommandExt},
    path::{Path, PathBuf},
    process::{Child, Command, Stdio},
    sync::{mpsc::{self, Receiver, SyncSender, Sender, TryRecvError}, Arc, atomic::{AtomicU64, Ordering}},
    thread,
    time::{Duration, Instant},
};
use windows_sys::Win32::{
    Foundation::HANDLE,
    UI::WindowsAndMessaging::{GetAncestor, IsIconic, IsWindowVisible, GA_ROOT},
    System::JobObjects::{AssignProcessToJobObject, CreateJobObjectW, SetInformationJobObject,
        JobObjectExtendedLimitInformation, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE},
};

enum Request { Command(SessionId, Action), Shutdown }
pub struct MpvPort {
    tx: SyncSender<Request>,
    rx: Receiver<Event>,
    latest: Arc<AtomicU64>,
}
impl MpvPort {
    pub fn spawn(video_hwnd: usize) -> Self {
        let (tx, requests) = mpsc::sync_channel(64);
        let (events, rx) = mpsc::channel();
        let latest = Arc::new(AtomicU64::new(0));
        let worker_latest = latest.clone();
        thread::spawn(move || supervise(video_hwnd, requests, events, worker_latest));
        Self { tx, rx, latest }
    }
}
impl PlaybackPort for MpvPort {
    fn send(&mut self, session: SessionId, action: Action) -> Result<(), String> {
        if matches!(&action, Action::Prepare | Action::Open { .. } | Action::Stop) { self.latest.store(session, Ordering::Release); }
        self.tx.try_send(Request::Command(session, action)).map_err(|e| format!("Команда не принята: {e}"))
    }
    fn poll(&mut self) -> Option<Event> { self.rx.try_recv().ok() }
}
impl Drop for MpvPort {
    fn drop(&mut self) { let _ = self.tx.try_send(Request::Shutdown); }
}

pub(crate) struct Job(OwnedHandle);
impl Job {
    pub(crate) fn new() -> Result<Self, String> {
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() { return Err(std::io::Error::last_os_error().to_string()); }
            let guard = Self(OwnedHandle::from_raw_handle(job));
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            if SetInformationJobObject(job, JobObjectExtendedLimitInformation,
                &limits as *const _ as *const _, std::mem::size_of_val(&limits) as u32) == 0 {
                return Err(std::io::Error::last_os_error().to_string());
            }
            Ok(guard)
        }
    }
    pub(crate) fn assign(&self, child: &Child) -> Result<(), String> {
        if unsafe { AssignProcessToJobObject(self.0.as_raw_handle() as HANDLE, child.as_raw_handle() as HANDLE) } == 0 {
            Err(std::io::Error::last_os_error().to_string())
        } else { Ok(()) }
    }
}


struct Running {
    child: Child,
    _job: Job,
    session: SessionId,
    pipe: String,
    writer: Option<SyncSender<Value>>,
    started: Instant,
    pending: Vec<Value>,
    loaded: bool,
    shader_dir: Option<tempfile::TempDir>,
    upscale_revision: Option<(u32, bool)>, // revision, RTX rather than ArtCNN
}
impl Drop for Running {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn send_event(tx: &Sender<Event>, session: SessionId, update: Update) {
    let _ = tx.send(Event { session, update });
}
fn executable() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    let dir = exe.parent().ok_or("Не найдена папка приложения")?;
    let candidate = dir.join("mpv").join("mpv.exe");
    if candidate.is_file() { Ok(candidate) }
    else { Err("Медиадвижок не установлен. Поместите mpv.exe и его DLL в папку mpv рядом с приложением.".into()) }
}
fn local_path(path: &Path) -> Result<String, String> {
    // No URL, pseudo protocol, pipe or arbitrary command strings from web content.
    let supplied = path.to_str().ok_or("Имя файла не представимо в UTF-8")?;
    let b = supplied.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
        return Err("Выберите файл с локального диска".into());
    }
    let path = path.canonicalize().map_err(|e| format!("Не удалось открыть файл: {e}"))?;
    if !path.is_file() { return Err("Выбранный объект не является обычным файлом".into()); }
    let raw = path.to_str().ok_or("Имя файла не представимо в UTF-8")?;
    let plain = raw.strip_prefix(r"\\?\").unwrap_or(raw);
    let b = plain.as_bytes();
    if b.len() < 3 || !b[0].is_ascii_alphabetic() || b[1] != b':' || b[2] != b'\\' {
        return Err("В этой версии поддерживаются только файлы с локального диска".into());
    }
    // Reject NTFS alternate data streams.
    if plain[2..].contains(':') { return Err("Неподдерживаемый путь".into()); }
    let ext = path.extension().and_then(|v| v.to_str()).unwrap_or("").to_ascii_lowercase();
    if !["mp4","mkv","webm","mov","avi","m4v","mp3","flac","wav","ogg","opus","m4a","aac"].contains(&ext.as_str()) {
        return Err("Неподдерживаемое расширение файла. Плейлисты и сетевые источники отключены.".into());
    }
    Ok(plain.to_owned())
}
fn launch(hwnd: usize, session: SessionId, path: Option<PathBuf>, volume: f64, muted: bool, repeat: bool, latest: &AtomicU64) -> Result<Running, String> {
    let file = path.as_deref().map(local_path).transpose()?;
    if latest.load(Ordering::Acquire) != session { return Err("Открытие отменено".into()); }
    let exe = executable()?;
    let pipe = format!(r"\\.\pipe\luminary-player-{}", uuid::Uuid::new_v4());
    let job = Job::new()?;
    let mut child = Command::new(exe)
        .args(["--no-config", "--idle=yes", "--force-window=yes", "--osc=no",
            "--input-default-bindings=no", "--input-vo-keyboard=no", "--load-scripts=no",
            "--ytdl=no", "--no-terminal", "--autoload-files=no", "--audio-display=no",
            "--network-timeout=5", "--access-references=no", "--input-media-keys=no",
            "--vo=gpu-next,gpu", "--hwdec=auto-safe"])
        .arg(format!("--wid={}", hwnd as u32))
        .arg(format!("--input-ipc-server={pipe}"))
        .stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null())
        .creation_flags(0x08000000) // CREATE_NO_WINDOW
        .spawn().map_err(|e| format!("Не удалось запустить mpv: {e}"))?;
    if let Err(e) = job.assign(&child) {
        let _ = child.kill(); let _ = child.wait();
        return Err(format!("Не удалось изолировать жизненный цикл движка: {e}"));
    }
    let mut pending = Vec::new();
    for (i, prop) in ["pause", "time-pos", "duration", "volume", "mute", "paused-for-cache", "video-params", "container-fps", "hwdec-current", "video-out-params", "frame-drop-count"].iter().enumerate() {
        pending.push(json!({"command":["observe_property", i + 1, prop]}));
    }
    pending.extend([
        json!({"command":["set_property","volume",volume]}),
        json!({"command":["set_property","mute",muted]}),
        json!({"command":["set_property","loop-file",if repeat {"inf"} else {"no"}]}),
    ]);
    if let Some(file) = file {
        pending.push(json!({"command":["loadfile",file,"replace"],"request_id":1}));
    } else {
        pending.push(json!({"command":["get_property","mpv-version"],"request_id":99}));
    }
    Ok(Running { child, _job: job, session, pipe, writer: None, started: Instant::now(), pending, loaded: false, shader_dir: None, upscale_revision: None })
}
fn write_json(writer: &mut File, v: &Value) -> Result<(), String> {
    let mut bytes = serde_json::to_vec(v).map_err(|e| e.to_string())?;
    bytes.push(b'\n');
    writer.write_all(&bytes).map_err(|e| e.to_string())
}
fn action_json(action: Action) -> Option<Value> {
    Some(match action {
        Action::Pause(v) => json!({"command":["set_property","pause",v],"request_id":2}),
        Action::Seek(v) if v.is_finite() => json!({"command":["seek",v.max(0.),"absolute","exact"],"request_id":2}),
        Action::Volume(v) if v.is_finite() => json!({"command":["set_property","volume",v.clamp(0.,100.)],"request_id":2}),
        Action::Mute(v) => json!({"command":["set_property","mute",v],"request_id":2}),
        Action::Repeat(v) => json!({"command":["set_property","loop-file",if v {"inf"} else {"no"}],"request_id":2}),
        _ => return None,
    })
}
// Request IDs are unique per mode transition. Ignore late responses from old revisions.
fn ai_request(revision: u32, kind: u64) -> u64 { 1000 + u64::from(revision) * 8 + kind }

fn upscale_command(r: &mut Running, enabled: bool, revision: u32) -> Result<Value, String> {
    let shaders = if enabled {
        if r.shader_dir.is_none() {
            let dir = tempfile::Builder::new().prefix("luminary-upscale-").tempdir()
                .map_err(|e| e.to_string())?;
            std::fs::write(dir.path().join("ArtCNN_C4F16.glsl"), MODEL_BYTES).map_err(|e| e.to_string())?;
            r.shader_dir = Some(dir);
        }
        let path = r.shader_dir.as_ref().unwrap().path().join("ArtCNN_C4F16.glsl");
        vec![path.to_str().ok_or("Недопустимый путь шейдера")?.to_owned()]
    } else { Vec::new() };
    Ok(json!({"command":["set_property","glsl-shaders",shaders],
        "request_id":ai_request(revision, if enabled { 0 } else { 1 })}))
}

fn rtx_command(scale: Option<RtxScale>, revision: u32) -> Value {
    // All values are fixed or produced by the bounded scale type. No user paths or commands.
    match scale {
        Some(scale) => json!({"command":["vf","add",format!("@luminary-rtx:d3d11vpp=scale={:.2}:scaling-mode=nvidia", scale.factor())],
            "request_id":ai_request(revision, 4)}),
        None => json!({"command":["vf","remove","@luminary-rtx"],"request_id":ai_request(revision, 5)}),
    }
}
fn output_size(data: &Value) -> Option<Size> {
    Some(Size { width: u32::try_from(data["w"].as_u64()?).ok()?,
        height: u32::try_from(data["h"].as_u64()?).ok()? })
}
fn source(data: &Value) -> Option<Source> {
    let w = u32::try_from(data["w"].as_u64()?).ok()?;
    let h = u32::try_from(data["h"].as_u64()?).ok()?;
    let dw = data["dw"].as_u64().and_then(|v| u32::try_from(v).ok()).unwrap_or(w);
    let dh = data["dh"].as_u64().and_then(|v| u32::try_from(v).ok()).unwrap_or(h);
    let gamma = data["gamma"].as_str().unwrap_or("");
    let hdr = matches!(gamma, "pq" | "hlg" | "smpte2084" | "arib-std-b67");
    Some(Source { coded: Size { width: w, height: h }, display: Size { width: dw, height: dh }, hdr })
}

fn render_stats(data: &Value) -> Option<RenderStats> {
    let fresh = data["fresh"].as_array()?;
    let mut stats = RenderStats { shader_passes: 0, shader_ms: 0.0, total_ms: 0.0 };
    for pass in fresh {
        let Some(ns) = pass["avg"].as_u64() else { continue; };
        let ms = ns as f64 / 1_000_000.0;
        stats.total_ms += ms;
        if pass["desc"].as_str().is_some_and(|desc| desc.contains("ArtCNN")) {
            stats.shader_passes += 1;
            stats.shader_ms += ms;
        }
    }
    Some(stats)
}

fn upscale_response(value: &Value) -> Option<Update> {
    let id = value["request_id"].as_u64()?;
    if id < 1000 { return None; }
    let revision = u32::try_from((id - 1000) / 8).ok()?;
    let ok = value["error"].as_str() == Some("success");
    match (id - 1000) % 8 {
        kind @ (0 | 1) => Some(Update::UpscaleApplied { revision, enabled: kind == 0, ok }),
        2 => Some(Update::UpscaleStats { revision, stats: if ok { render_stats(&value["data"]) } else { None } }),
        3 => Some(Update::UpscaleSuspended { revision, ok }),
        kind @ (4 | 5) => Some(Update::RtxApplied { revision, enabled: kind == 4, ok }),
        6 => Some(Update::RtxSuspended { revision, ok }),
        _ => None,
    }
}

fn read_events(reader: File, session: SessionId, tx: Sender<Event>, life: Sender<(SessionId, bool)>) {
    let mut lines = BufReader::new(reader);
    let mut line = String::new();
    loop {
        line.clear();
        match lines.read_line(&mut line) { Ok(0) | Err(_) => break, Ok(_) => {} }
        let Ok(value) = serde_json::from_str::<Value>(&line) else { continue; };
        let data = &value["data"];
        let update = match value["event"].as_str() {
            Some("file-loaded") => { let _ = life.send((session, true)); Some(Update::Loaded) }
            Some("end-file") => match value["reason"].as_str() {
                Some("eof") => Some(Update::Ended),
                Some("error") => Some(Update::Failed(format!("Ошибка воспроизведения: {}", value["file_error"].as_str().unwrap_or("не удалось декодировать файл")))),
                _ => None,
            },
            Some("property-change") => match value["name"].as_str() {
                Some("pause") => data.as_bool().map(Update::Paused),
                Some("time-pos") => data.as_f64().map(Update::Position),
                Some("duration") => Some(Update::Duration(data.as_f64())),
                Some("volume") => data.as_f64().map(Update::Volume),
                Some("mute") => data.as_bool().map(Update::Muted),
                Some("paused-for-cache") => data.as_bool().map(Update::Buffering),
                Some("video-params") => Some(Update::VideoSource(source(data))),
                Some("container-fps") => Some(Update::VideoFps(data.as_f64())),
                Some("hwdec-current") => Some(Update::NativeD3d11(data.as_str() == Some("d3d11va"))),
                Some("video-out-params") => Some(Update::VideoOutput(output_size(data))),
                Some("frame-drop-count") => Some(Update::DroppedFrames(data.as_u64())),
                _ => None,
            },
            _ if value["request_id"].as_u64().is_some_and(|id| id >= 1000) => upscale_response(&value),
            _ if value["request_id"].as_i64() == Some(99) => {
                if value["error"].as_str() == Some("success") && data.as_str().is_some_and(|v| !v.is_empty()) {
                    let _ = life.send((session, true));
                    Some(Update::Ready)
                } else { Some(Update::Failed("Движок не подтвердил готовность IPC".into())) }
            }
            _ if value["error"].as_str().is_some_and(|e| e != "success") => {
                let message = format!("mpv: {}", value["error"].as_str().unwrap_or("ошибка"));
                if value["request_id"].as_i64() == Some(1) { Some(Update::Failed(message)) } else { Some(Update::Warning(message)) }
            }
            _ => None,
        };
        if let Some(update) = update { send_event(&tx, session, update); }
    }
    let _ = life.send((session, false));
}
fn write_commands(mut pipe: File, commands: Receiver<Value>, session: SessionId, life: Sender<(SessionId, bool)>) {
    while let Ok(command) = commands.recv() {
        if write_json(&mut pipe, &command).is_err() { let _ = life.send((session, false)); return; }
    }
}
fn supervise(hwnd: usize, requests: Receiver<Request>, events: Sender<Event>, latest: Arc<AtomicU64>) {
    let (life_tx, life_rx) = mpsc::channel();
    let mut running: Option<Running> = None;
    loop {
        if running.as_ref().is_some_and(|r| r.session != latest.load(Ordering::Acquire)) { drop(running.take()); }
        match requests.recv_timeout(Duration::from_millis(30)) {
            Ok(Request::Shutdown) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Ok(Request::Command(session, Action::Prepare)) => {
                if session != latest.load(Ordering::Acquire) { continue; }
                drop(running.take());
                match launch(hwnd, session, None, 70., false, false, &latest) {
                    Ok(r) => running = Some(r),
                    Err(e) => send_event(&events, session, Update::Failed(e)),
                }
            }
            Ok(Request::Command(session, Action::Open { path, volume, muted, repeat })) => {
                if session != latest.load(Ordering::Acquire) { continue; }
                drop(running.take());
                match launch(hwnd, session, Some(path), volume, muted, repeat, &latest) {
                    Ok(r) => running = Some(r),
                    Err(e) => send_event(&events, session, Update::Failed(e)),
                }
            }
            Ok(Request::Command(_, Action::Stop)) => { drop(running.take()); }
            Ok(Request::Command(session, action)) => {
                if let Some(r) = running.as_mut().filter(|r| r.session == session) {
                    let v = match action {
                        Action::SetUpscale { enabled, revision } if enabled && r.upscale_revision.is_some_and(|(_, rtx)| rtx) => {
                            send_event(&events, session, Update::UpscaleApplied { revision, enabled, ok: false });
                            None
                        }
                        Action::SetUpscale { enabled, revision } => match upscale_command(r, enabled, revision) {
                            Ok(v) => {
                                r.upscale_revision = enabled.then_some((revision, false));
                                Some(v)
                            }
                            Err(_) => {
                                send_event(&events, session, Update::UpscaleApplied { revision, enabled, ok: false });
                                None
                            }
                        },
                        Action::SetRtx { scale, revision } => {
                            let enabled = scale.is_some();
                            if enabled && r.upscale_revision.is_some_and(|(_, rtx)| !rtx) {
                                send_event(&events, session, Update::RtxApplied { revision, enabled, ok: false });
                                None
                            } else {
                                r.upscale_revision = enabled.then_some((revision, true));
                                Some(rtx_command(scale, revision))
                            }
                        }
                        Action::UpscaleStats { revision } => Some(json!({"command":["get_property","vo-passes"],
                            "request_id":ai_request(revision, 2)})),
                        other => action_json(other),
                    };
                    if let Some(v) = v {
                        if let Some(writer) = r.writer.as_mut() {
                            if writer.try_send(v).is_err() { send_event(&events, session, Update::Warning("Медиадвижок не принимает команды".into())); }
                        } else if r.pending.len() < 64 { r.pending.push(v); }
                        else { send_event(&events, session, Update::Warning("Очередь команд заполнена".into())); }
                    }
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
        let mut failure = None;
        if let Some(r) = running.as_mut() {
            loop {
                match life_rx.try_recv() {
                    Ok((s, loaded)) if s == r.session => {
                        if loaded { r.loaded = true; } else { failure = Some("Связь с медиадвижком потеряна".into()); }
                    }
                    Ok(_) => {}
                    Err(TryRecvError::Empty | TryRecvError::Disconnected) => break,
                }
            }
            match r.child.try_wait() {
                Ok(Some(status)) => failure = Some(format!("Медиадвижок завершился: {status}")),
                Err(e) => failure = Some(e.to_string()),
                Ok(None) => {}
            }
            if failure.is_none() && r.writer.is_none() {
                if let Ok(writer) = OpenOptions::new().read(true).write(true).open(&r.pipe) {
                    match writer.try_clone() {
                        Ok(reader) => {
                            let (tx, life, session) = (events.clone(), life_tx.clone(), r.session);
                            thread::spawn(move || read_events(reader, session, tx, life));
                            let (command_tx, command_rx) = mpsc::sync_channel(128);
                            let writer_life = life_tx.clone();
                            thread::spawn(move || write_commands(writer, command_rx, session, writer_life));
                            for v in r.pending.drain(..) {
                                if command_tx.try_send(v).is_err() { failure = Some("Канал команд недоступен".into()); break; }
                            }
                            r.writer = Some(command_tx);
                        }
                        Err(e) => failure = Some(e.to_string()),
                    }
                }
            }
            // Native window state is observed on the worker too: egui may stop repainting
            // while minimized. This removes the shader even without UI ticks.
            if let Some((revision, rtx)) = r.upscale_revision {
                let root = unsafe { GetAncestor(hwnd as _, GA_ROOT) };
                let hidden = root.is_null() || unsafe { IsIconic(root) != 0 || IsWindowVisible(root) == 0 };
                if hidden {
                    if let Some(writer) = r.writer.as_ref() {
                        let clear = if rtx {
                            json!({"command":["vf","remove","@luminary-rtx"],"request_id":ai_request(revision, 6)})
                        } else {
                            json!({"command":["set_property","glsl-shaders",[]],"request_id":ai_request(revision, 3)})
                        };
                        if writer.try_send(clear).is_ok() { r.upscale_revision = None; }
                    }
                }
            }
            if !r.loaded && r.started.elapsed() > Duration::from_secs(20) {
                failure = Some("Медиадвижок не открыл файл за 20 секунд".into());
            }
            if let Some(e) = failure { send_event(&events, r.session, Update::Failed(e)); drop(running.take()); }
        }
    }
}

#[cfg(test)]
mod upscale_ipc_tests {
    use super::*;
    #[test]
    fn response_distinguishes_acknowledgement_and_render_evidence() {
        let reply = json!({"request_id":ai_request(7, 0),"error":"success"});
        assert!(matches!(upscale_response(&reply),
            Some(Update::UpscaleApplied { revision: 7, enabled: true, ok: true })));
        let reply = json!({"request_id":ai_request(7, 2),"error":"success",
            "data":{"fresh":[{"desc":"ArtCNN C4F16 (Conv2D)","avg":2500000},{"desc":"scale","avg":1000000}]}});
        match upscale_response(&reply) {
            Some(Update::UpscaleStats { revision: 7, stats: Some(s) }) => {
                assert_eq!(s.shader_passes, 1);
                assert_eq!(s.shader_ms, 2.5);
                assert_eq!(s.total_ms, 3.5);
            }
            _ => panic!("missing render statistics"),
        }
    }
    #[test]
    fn no_source_and_hdr_are_detected() {
        assert!(source(&Value::Null).is_none());
        let hdr = source(&json!({"w":1920,"h":1080,"gamma":"pq"})).unwrap();
        assert!(hdr.hdr);
        assert_eq!(hdr.display, Size { width: 1920, height: 1080 });
    }
    #[test]
    fn rtx_command_is_bounded_and_removes_only_our_filter() {
        let scale = RtxScale::from_quarters(8).unwrap();
        let cmd = rtx_command(Some(scale), 2);
        assert_eq!(cmd["command"][2], "@luminary-rtx:d3d11vpp=scale=2.00:scaling-mode=nvidia");
        let removed = rtx_command(None, 3);
        assert_eq!(removed["command"][2], "@luminary-rtx");
        assert!(matches!(upscale_response(&json!({"request_id":ai_request(2, 4),"error":"success"})),
            Some(Update::RtxApplied { revision: 2, enabled: true, ok: true })));
    }

}
