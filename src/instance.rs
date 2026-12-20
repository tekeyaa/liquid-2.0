//! Single instance coordination: secondary launches may request a new window,
//! but never run arbitrary commands or write the profile concurrently.
use std::{fs::{self, File, OpenOptions}, io::{self,Read,Write}, path::PathBuf,
    sync::{Arc,atomic::{AtomicBool,Ordering}}, thread, time::Duration};
use fs2::FileExt;
use url::Url;
use winit::event_loop::EventLoopProxy;
use crate::{AppEvent,address};
const LIMIT: u64 = 8192;

pub enum Start { Primary(Instance), Forwarded }
pub struct Instance {
    _lock: File,
    request: PathBuf,
    stop: Arc<AtomicBool>,
    worker: Option<thread::JoinHandle<()>>,
}
impl Instance {
    pub fn start(initial: &Url) -> io::Result<Start> {
        let dir = directories::ProjectDirs::from("","","liquid")
            .ok_or_else(|| io::Error::other("No application data directory"))?.data_local_dir().to_owned();
        fs::create_dir_all(&dir)?;
        let lock = OpenOptions::new().create(true).truncate(false).read(true).write(true).open(dir.join("instance.lock"))?;
        let request = dir.join("new-window.request");
        match FileExt::try_lock_exclusive(&lock) {
            Ok(()) => Ok(Start::Primary(Self { _lock: lock,request,stop:Arc::new(AtomicBool::new(false)),worker:None })),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock || e.raw_os_error() == fs2::lock_contended_error().raw_os_error() => {
                if initial.as_str().len() as u64 > LIMIT { return Err(io::Error::other("Address too long")); }
                let mut file = tempfile::NamedTempFile::new_in(&dir)?;
                file.write_all(initial.as_str().as_bytes())?;
                file.persist_noclobber(&request).map_err(|e| e.error)?;
                Ok(Start::Forwarded)
            }
            Err(e) => Err(e),
        }
    }

    pub fn watch(&mut self, proxy: EventLoopProxy<AppEvent>) {
        let path = self.request.clone();
        let stop = self.stop.clone();
        self.worker = Some(thread::spawn(move || {
            while !stop.load(Ordering::Acquire) {
                if let Ok(meta) = fs::symlink_metadata(&path) {
                    let result = if meta.file_type().is_file() && meta.len() <= LIMIT {
                        File::open(&path).and_then(|f| {
                            let mut raw = String::new(); f.take(LIMIT+1).read_to_string(&mut raw)?;
                            Ok(raw)
                        }).ok().filter(|s| s.len() as u64 <= LIMIT)
                            .and_then(|s| Url::parse(&s).ok())
                            .filter(|url| url.as_str() == address::HOME || address::is_http(url))
                    } else { None };
                    let _ = fs::remove_file(&path);
                    if let Some(url) = result { let _ = proxy.send_event(AppEvent::NewWindow(url)); }
                }
                thread::sleep(Duration::from_millis(250));
            }
        }));
    }
}
impl Drop for Instance {
    fn drop(&mut self) {
        self.stop.store(true,Ordering::Release);
        if let Some(worker) = self.worker.take() { let _ = worker.join(); }
    }
}
