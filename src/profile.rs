use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::{fs, io::{self,Write,Read}, path::PathBuf};
use url::Url;
use crate::address::is_http;

const LIMIT: usize = 500;

// History should not retain OAuth fragments or common credential query keys.
pub fn history_url(url: &Url) -> String {
    let mut clean = url.clone();
    clean.set_fragment(None);
    let mut removed = false;
    let mut retained = Vec::new();
    for (key,value) in url.query_pairs() {
        if matches!(key.to_ascii_lowercase().as_str(), "token"|"access_token"|"id_token"|"refresh_token"|"code"|"password"|"api_key"|"apikey"|"auth"|"session"|"client_secret") {
            removed = true;
        } else { retained.push((key.into_owned(),value.into_owned())); }
    }
    if removed {
        clean.set_query(None);
        if !retained.is_empty() { clean.query_pairs_mut().extend_pairs(retained); }
    }
    clean.to_string()
}


#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Site {
    pub title: String,
    pub url: String,
}

#[derive(Clone, Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub bookmarks: Vec<Site>,
    pub history: Vec<Site>,
    pub settings: crate::features::settings::Settings,
}

impl Profile {
    fn path() -> io::Result<PathBuf> {
        ProjectDirs::from("", "", "liquid")
            .map(|dirs| dirs.data_local_dir().join("profile.json"))
            .ok_or_else(|| io::Error::other("No application data directory"))
    }

    pub fn load() -> (Self, Option<String>) {
        let loaded = Self::path().and_then(|path| {
            let mut bytes = Vec::new();
            fs::File::open(path)?.take(16*1024*1024+1).read_to_end(&mut bytes)?;
            if bytes.len() > 16*1024*1024 { return Err(io::Error::other("Profile exceeds size limit")); }
            Ok(bytes)
        });
        match loaded {
            Ok(bytes) => match serde_json::from_slice::<Self>(&bytes) {
                Ok(mut profile) => {
                    let clean = |sites: &mut Vec<Site>| {
                        sites.retain(|site| site.url.len() <= 8192 && Url::parse(&site.url).is_ok_and(|url| is_http(&url)));
                        for site in sites.iter_mut() { site.title = site.title.chars().take(512).collect(); }
                        sites.truncate(LIMIT);
                    };
                    clean(&mut profile.bookmarks);
                    clean(&mut profile.history);
                    for site in &mut profile.history {
                        if let Ok(url) = Url::parse(&site.url) { site.url = history_url(&url); }
                    }
                    (profile, None)
                }
                Err(error) => (Self::default(), Some(format!("Could not read profile: {error}"))),
            },
            Err(error) if error.kind() == io::ErrorKind::NotFound => (Self::default(), None),
            Err(error) => (Self::default(), Some(format!("Could not read profile: {error}"))),
        }
    }

    pub fn save(&self) -> io::Result<()> {
        let path = Self::path()?;
        let dir = path.parent().ok_or_else(|| io::Error::other("No profile directory"))?;
        fs::create_dir_all(dir)?;
        let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
        let bytes = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        tmp.write_all(&bytes)?;
        tmp.as_file().sync_all()?;
        tmp.persist(path).map_err(|e| e.error)?;
        Ok(())
    }

    pub fn visit(&mut self, url: &Url, title: &str) -> bool {
        if !self.settings.record_history || !is_http(url) || url.as_str().len() > 8192 {
            return false;
        }
        let url = history_url(url);
        if self.history.first().is_some_and(|item| item.url == url && item.title == title) {
            return false;
        }
        self.history.retain(|item| item.url != url);
        self.history.insert(0, Site { title: title.chars().take(512).collect(), url });
        self.history.truncate(LIMIT);
        true
    }

    pub fn update_history_title(&mut self, url: &Url, title: &str) -> bool {
        if !self.settings.record_history { return false; }
        let title: String = title.chars().take(512).collect();
        if let Some(site) = self.history.iter_mut().find(|site| site.url == history_url(url)) {
            if site.title != title { site.title = title; return true; }
        }
        false
    }

    pub fn remove_history(&mut self, url: &str) -> bool {
        let before = self.history.len();
        self.history.retain(|site| site.url != url);
        before != self.history.len()
    }

    pub fn is_bookmarked(&self, url: &Url) -> bool {
        self.bookmarks.iter().any(|item| item.url == url.as_str())
    }

    pub fn toggle_bookmark(&mut self, url: &Url, title: &str) -> bool {
        if !is_http(url) { return false; }
        if self.is_bookmarked(url) {
            self.bookmarks.retain(|item| item.url != url.as_str());
        } else {
            self.bookmarks.insert(0, Site { title: title.into(), url: url.to_string() });
            self.bookmarks.truncate(LIMIT);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn history_updates_title_and_deduplicates() {
        let mut profile = Profile::default();
        let url = Url::parse("https://example.org/").unwrap();
        assert!(profile.visit(&url, "Loading"));
        assert!(profile.visit(&url, "Example"));
        assert!(!profile.visit(&url, "Example"));
        assert_eq!(profile.history.len(), 1);
        assert_eq!(profile.history[0].title, "Example");
    }
    #[test]
    fn history_omits_common_credentials() {
        let url = Url::parse("https://example.org/?q=rust&access_token=secret#token=other").unwrap();
        assert_eq!(history_url(&url),"https://example.org/?q=rust");
    }
    #[test]
    fn history_opt_out_prevents_new_visits_and_title_updates() {
        let mut profile = Profile::default();
        let url = Url::parse("https://example.org/").unwrap();
        assert!(profile.visit(&url, "Original"));
        profile.settings.record_history = false;
        assert!(!profile.visit(&url, "New"));
        assert!(!profile.update_history_title(&url, "New"));
        assert_eq!(profile.history[0].title, "Original");
        assert!(profile.remove_history(url.as_str()));
        assert!(profile.history.is_empty());
    }
    #[test]
    fn bookmark_toggle() {
        let mut profile = Profile::default();
        let url = Url::parse("https://example.org/").unwrap();
        assert!(profile.toggle_bookmark(&url, "Example"));
        assert!(profile.is_bookmarked(&url));
        assert!(profile.toggle_bookmark(&url, "Example"));
        assert!(!profile.is_bookmarked(&url));
    }
}

/// Keep at most one pending snapshot, replacing it as newer changes arrive.
pub struct Writer {
    slot: std::sync::Arc<(std::sync::Mutex<(Option<Profile>,bool)>,std::sync::Condvar)>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl Writer {
    pub fn new(proxy: winit::event_loop::EventLoopProxy<crate::AppEvent>) -> Self {
        let slot = std::sync::Arc::new((std::sync::Mutex::new((None::<Profile>,false)),std::sync::Condvar::new()));
        let worker = slot.clone();
        let thread = std::thread::spawn(move || {
            loop {
                let snapshot = {
                    let mut state = worker.0.lock().unwrap_or_else(|e|e.into_inner());
                    while state.0.is_none() && !state.1 {
                        state = worker.1.wait(state).unwrap_or_else(|e|e.into_inner());
                    }
                    if state.0.is_none() && state.1 { break; }
                    state.0.take()
                };
                if let Some(snapshot) = snapshot && snapshot.save().is_err() {
                    let _ = proxy.send_event(crate::AppEvent::ProfileError);
                }
            }
        });
        Self { slot,thread:Some(thread) }
    }
    pub fn submit(&self, profile: &Profile) {
        let mut state = self.slot.0.lock().unwrap_or_else(|e|e.into_inner());
        state.0 = Some(profile.clone());
        self.slot.1.notify_one();
    }
}
impl Drop for Writer {
    fn drop(&mut self) {
        {
            let mut state = self.slot.0.lock().unwrap_or_else(|e|e.into_inner());
            state.1 = true;
            self.slot.1.notify_one();
        }
        if let Some(thread) = self.thread.take() { let _ = thread.join(); }
    }
}
