use directories::ProjectDirs;
use serde::{Deserialize, Serialize};
use std::{fs, io, path::PathBuf};
use url::Url;
use crate::address::is_http;

const LIMIT: usize = 500;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
pub struct Site {
    pub title: String,
    pub url: String,
}

#[derive(Default, Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    pub bookmarks: Vec<Site>,
    pub history: Vec<Site>,
}

impl Profile {
    fn path() -> io::Result<PathBuf> {
        ProjectDirs::from("", "", "liquid")
            .map(|dirs| dirs.data_local_dir().join("profile.json"))
            .ok_or_else(|| io::Error::other("No application data directory"))
    }

    pub fn load() -> (Self, Option<String>) {
        let loaded = Self::path().and_then(fs::read);
        match loaded {
            Ok(bytes) => match serde_json::from_slice::<Self>(&bytes) {
                Ok(mut profile) => {
                    let clean = |sites: &mut Vec<Site>| {
                        sites.retain(|site| Url::parse(&site.url).is_ok_and(|url| is_http(&url)));
                        sites.truncate(LIMIT);
                    };
                    clean(&mut profile.bookmarks);
                    clean(&mut profile.history);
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
        let tmp = path.with_extension("tmp");
        let bytes = serde_json::to_vec_pretty(self).map_err(io::Error::other)?;
        fs::write(&tmp, bytes)?;
        fs::rename(tmp, path)
    }

    pub fn visit(&mut self, url: &Url, title: &str) -> bool {
        if !is_http(url) {
            return false;
        }
        let url = url.as_str().to_owned();
        if self.history.first().is_some_and(|item| item.url == url && item.title == title) {
            return false;
        }
        self.history.retain(|item| item.url != url);
        self.history.insert(0, Site { title: title.into(), url });
        self.history.truncate(LIMIT);
        true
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
    fn bookmark_toggle() {
        let mut profile = Profile::default();
        let url = Url::parse("https://example.org/").unwrap();
        assert!(profile.toggle_bookmark(&url, "Example"));
        assert!(profile.is_bookmarked(&url));
        assert!(profile.toggle_bookmark(&url, "Example"));
        assert!(!profile.is_bookmarked(&url));
    }
}
