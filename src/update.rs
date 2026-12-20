//! Release updates for official liquid Windows x64 builds.
//! The network worker sends messages to the UI loop; it never replaces
//! the executable or forces the browser to shut down.
use std::{
    error::Error, fs::File, io::{self, Read, Seek, SeekFrom}, path::PathBuf,
};
use semver::Version;
use serde::Deserialize;
use sha2::{Digest, Sha256};
use tempfile::NamedTempFile;

const REPO: &str = "tekeyaa/liquid-2.0";
const RELEASES: &str = "https://api.github.com/repos/tekeyaa/liquid-2.0/releases?per_page=50";
const ASSET: &str = "liquid-windows-x64.exe";
const MAX_SIZE: u64 = 1024 * 1024 * 1024;
const MIN_SIZE: u64 = 1024;
const RELEASE_RESPONSE_LIMIT: u64 = 4 * 1024 * 1024;
const CHECK_INTERVAL_SECS: u64 = 30 * 60;

#[derive(Debug, Deserialize)]
struct Release {
    tag_name: String,
    draft: bool,
    prerelease: bool,
    assets: Vec<Asset>,
}

#[derive(Debug, Deserialize)]
struct Asset {
    name: String,
    state: String,
    browser_download_url: String,
    size: u64,
    digest: Option<String>,
}

#[derive(Debug, Clone)]
struct Candidate {
    version: Version,
    url: String,
    size: u64,
    digest: [u8; 32],
}

fn parse_digest(value: &str) -> Option<[u8; 32]> {
    let hex = value.strip_prefix("sha256:")?;
    if hex.len() != 64 || !hex.is_ascii() { return None; }
    let mut digest = [0; 32];
    for (i, pair) in hex.as_bytes().chunks_exact(2).enumerate() {
        let s = std::str::from_utf8(pair).ok()?;
        if !s.bytes().all(|b| b.is_ascii_hexdigit()) { return None; }
        digest[i] = u8::from_str_radix(s, 16).ok()?;
    }
    Some(digest)
}

fn candidate(release: Release, current: &Version) -> Option<Candidate> {
    if release.draft { return None; }
    let version = Version::parse(release.tag_name.strip_prefix('v')?).ok()?;
    // Stable installations remain on the stable channel; alpha builds follow
    // both subsequent prereleases and stable releases.
    if current.pre.is_empty() && (release.prerelease || !version.pre.is_empty()) {
        return None;
    }
    // Ignore build metadata: no replacement with the same SemVer precedence.
    if version.cmp_precedence(current).is_le() { return None; }
    if release.tag_name != format!("v{version}") || !version.build.is_empty() { return None; }
    let expected_url = format!("https://github.com/{REPO}/releases/download/{}/{ASSET}", release.tag_name);
    let mut assets = release.assets.into_iter().filter(|a| a.name == ASSET);
    let asset = assets.next()?;
    if assets.next().is_some() || asset.state != "uploaded" ||
        asset.browser_download_url != expected_url || !(MIN_SIZE..=MAX_SIZE).contains(&asset.size)
    {
        return None;
    }
    let digest = parse_digest(asset.digest.as_deref()?)?;
    Some(Candidate { version, url: expected_url, size: asset.size, digest })
}

fn select(releases: Vec<Release>, current: &Version) -> Option<Candidate> {
    releases.into_iter().filter_map(|r| candidate(r, current))
        .max_by(|a, b| a.version.cmp_precedence(&b.version))
}

/// Recheck the file immediately before replacing the program. A PE header must
/// identify an AMD64 executable, not an arbitrary payload or another platform.
fn verify_pe(file: &mut File) -> io::Result<()> {
    file.seek(SeekFrom::Start(0))?;
    let mut dos = [0_u8; 64];
    file.read_exact(&mut dos)?;
    if &dos[..2] != b"MZ" {
        return Err(io::Error::other("Asset is not a Windows executable"));
    }
    let offset = u32::from_le_bytes(dos[60..64].try_into().unwrap()) as u64;
    let length = file.metadata()?.len();
    if offset < 64 || offset.checked_add(26).is_none_or(|end| end > length) {
        return Err(io::Error::other("Invalid PE header offset"));
    }
    file.seek(SeekFrom::Start(offset))?;
    let mut pe = [0_u8; 26];
    file.read_exact(&mut pe)?;
    let machine = u16::from_le_bytes([pe[4], pe[5]]);
    let characteristics = u16::from_le_bytes([pe[22], pe[23]]);
    let magic = u16::from_le_bytes([pe[24], pe[25]]);
    if &pe[..4] != b"PE\0\0" || machine != 0x8664 || magic != 0x020b ||
        characteristics & 0x0002 == 0 || characteristics & 0x2000 != 0
    {
        return Err(io::Error::other("Asset is not an x86-64 PE executable"));
    }
    Ok(())
}

fn verify_digest(file: &mut File, expected_size: u64, expected_hash: &[u8; 32]) -> io::Result<()> {
    if file.metadata()?.len() != expected_size {
        return Err(io::Error::other("Update file size mismatch"));
    }
    file.seek(SeekFrom::Start(0))?;
    let mut hasher = Sha256::new();
    let mut block = [0_u8; 64 * 1024];
    let mut total = 0_u64;
    loop {
        let count = file.read(&mut block)?;
        if count == 0 { break; }
        total += count as u64;
        if total > expected_size { return Err(io::Error::other("Update file changed during verification")); }
        hasher.update(&block[..count]);
    }
    let actual: [u8; 32] = hasher.finalize().into();
    if total != expected_size || actual != *expected_hash {
        return Err(io::Error::other("Update SHA-256 mismatch"));
    }
    verify_pe(file)
}

#[derive(Debug)]
pub struct Prepared {
    version: Version,
    file: NamedTempFile,
    digest: [u8; 32],
    size: u64,
}

impl Prepared {
    pub fn version(&self) -> &Version { &self.version }

    pub fn install(mut self) -> Result<PathBuf, Box<dyn Error>> {
        let current = Version::parse(env!("CARGO_PKG_VERSION"))?;
        if self.version.cmp_precedence(&current).is_le() {
            return Err(io::Error::other("An update must be newer than the running build").into());
        }
        verify_digest(self.file.as_file_mut(), self.size, &self.digest)?;
        #[cfg(all(target_os = "windows", target_arch = "x86_64", feature = "official-updates"))]
        {
            // Operates on this process's executable only. No shell, admin
            // privileges, installer arguments or arbitrary target paths.
            let executable = std::env::current_exe()?;
            self_replace::self_replace(self.file.path())?;
            Ok(executable)
        }
        #[cfg(not(all(target_os = "windows", target_arch = "x86_64", feature = "official-updates")))]
        Err(io::Error::other("Automatic replacement is not enabled for this build").into())
    }
}

#[derive(Debug)]
pub enum Event {
    Checking,
    Downloading(Version),
    UpToDate,
    Failed(String),
    Ready(Prepared),
}

pub struct State {
    pub label: String,
    pub ready: Option<Prepared>,
}

impl State {
    pub fn new() -> Self {
        Self {
            label: format!("liquid {}", env!("CARGO_PKG_VERSION")),
            ready: None,
        }
    }

    pub fn handle(&mut self, event: Event) {
        match event {
            Event::Checking => self.label = "Checking GitHub for updates…".into(),
            Event::Downloading(version) => self.label = format!("Downloading {version}…"),
            Event::UpToDate => self.label = format!("liquid {} · Up to date", env!("CARGO_PKG_VERSION")),
            Event::Failed(reason) => {
                self.label = "Update check failed · will retry".into();
                eprintln!("liquid update: {reason}");
            }
            Event::Ready(update) => {
                self.label = format!("Update {} ready · installs on exit", update.version());
                self.ready = Some(update);
            }
        }
    }
}

#[cfg(all(target_os = "windows", target_arch = "x86_64", feature = "official-updates", not(debug_assertions)))]
mod worker {
    use super::*;
    use crate::AppEvent;
    use reqwest::{blocking::Client, redirect::Policy};
    use std::{io::Write, thread, time::Duration};
    use winit::event_loop::EventLoopProxy;

    fn client() -> Result<Client, reqwest::Error> {
        Client::builder()
            .user_agent(concat!("liquid/", env!("CARGO_PKG_VERSION")))
            .https_only(true)
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(300))
            .redirect(Policy::custom(|attempt| {
                let allowed = attempt.url().scheme() == "https"
                    && attempt.url().port_or_known_default() == Some(443)
                    && attempt.url().username().is_empty()
                    && attempt.url().password().is_none()
                    && matches!(attempt.url().host_str(),
                        Some("api.github.com" | "github.com" | "release-assets.githubusercontent.com" |
                            "objects.githubusercontent.com" | "github-releases.githubusercontent.com"));
                if allowed && attempt.previous().len() < 5 {
                    attempt.follow()
                } else {
                    attempt.error("Refused update redirect")
                }
            }))
            .build()
    }

    fn check(client: &Client, current: &Version) -> Result<Option<Candidate>, Box<dyn Error>> {
        let response = client.get(RELEASES)
            .header("Accept", "application/vnd.github+json")
            .send()?.error_for_status()?;
        let mut bytes = Vec::new();
        response.take(RELEASE_RESPONSE_LIMIT + 1).read_to_end(&mut bytes)?;
        if bytes.len() as u64 > RELEASE_RESPONSE_LIMIT {
            return Err(io::Error::other("Release metadata is too large").into());
        }
        Ok(select(serde_json::from_slice::<Vec<Release>>(&bytes)?, current))
    }

    fn download(client: &Client, candidate: Candidate) -> Result<Prepared, Box<dyn Error>> {
        let mut response = client.get(&candidate.url).send()?.error_for_status()?;
        if response.content_length().is_some_and(|len| len != candidate.size) {
            return Err(io::Error::other("GitHub update size differs from release metadata").into());
        }
        let mut file = tempfile::Builder::new().prefix("liquid-update-").suffix(".exe").tempfile()?;
        let copied = io::copy(&mut response.by_ref().take(candidate.size + 1), &mut file)?;
        file.flush()?;
        file.as_file().sync_all()?;
        if copied != candidate.size {
            return Err(io::Error::other("Incomplete or oversized update download").into());
        }
        verify_digest(file.as_file_mut(), candidate.size, &candidate.digest)?;
        Ok(Prepared { version: candidate.version, file, digest: candidate.digest, size: candidate.size })
    }

    pub fn start(proxy: EventLoopProxy<AppEvent>) {
        thread::spawn(move || {
            let current = Version::parse(env!("CARGO_PKG_VERSION")).expect("Cargo package version");
            let post = |event| proxy.send_event(AppEvent::Update(event)).is_ok();
            loop {
                if !post(Event::Checking) { return; }
                let result = (|| -> Result<Option<Prepared>, Box<dyn Error>> {
                    let client = client()?;
                    let Some(candidate) = check(&client, &current)? else { return Ok(None); };
                    if !post(Event::Downloading(candidate.version.clone())) { return Ok(None); }
                    Ok(Some(download(&client, candidate)?))
                })();
                match result {
                    Ok(Some(update)) => { post(Event::Ready(update)); return; }
                    Ok(None) => { if !post(Event::UpToDate) { return; } }
                    Err(error) => { if !post(Event::Failed(error.to_string())) { return; } }
                }
                thread::sleep(Duration::from_secs(CHECK_INTERVAL_SECS));
            }
        });
    }
}

pub fn start(proxy: winit::event_loop::EventLoopProxy<crate::AppEvent>) {
    #[cfg(all(target_os = "windows", target_arch = "x86_64", feature = "official-updates", not(debug_assertions)))]
    worker::start(proxy);
    #[cfg(not(all(target_os = "windows", target_arch = "x86_64", feature = "official-updates", not(debug_assertions))))]
    let _ = proxy;
}

#[cfg(test)]
mod tests {
    use super::*;
    fn release(tag: &str, prerelease: bool) -> Release {
        Release {
            tag_name: tag.into(), draft: false, prerelease,
            assets: vec![Asset {
                name: ASSET.into(), state: "uploaded".into(),
                browser_download_url: format!("https://github.com/{REPO}/releases/download/{tag}/{ASSET}"),
                size: 12_345, digest: Some(format!("sha256:{}", "ab".repeat(32))),
            }],
        }
    }

    #[test]
    fn alpha_channel_selects_newest_not_first() {
        let current = Version::parse("2.0.0-alpha.2").unwrap();
        let selected = select(vec![
            release("v2.0.0-alpha.1", true),
            release("v2.0.0-alpha.3", true),
            release("v2.0.0", false),
        ], &current).unwrap();
        assert_eq!(selected.version, Version::parse("2.0.0").unwrap());
    }

    #[test]
    fn stable_ignores_prereleases_and_no_downgrades() {
        let current = Version::parse("2.0.0").unwrap();
        assert!(select(vec![release("v2.1.0-alpha.1", true), release("v1.9.9", false),
            release("v2.0.0", false)], &current).is_none());
    }

    #[test]
    fn rejects_wrong_repo_digest_draft_and_size() {
        let cur = Version::parse("2.0.0").unwrap();
        let mut r = release("v2.0.1", false);
        r.assets[0].browser_download_url = "https://example.com/payload.exe".into();
        assert!(candidate(r, &cur).is_none());
        let mut r = release("v2.0.1", false);
        r.assets[0].digest = Some("sha256:wrong".into());
        assert!(candidate(r, &cur).is_none());
        let mut r = release("v2.0.1", false);
        r.draft = true;
        assert!(candidate(r, &cur).is_none());
        let mut r = release("v2.0.1", false);
        r.assets[0].size = MAX_SIZE + 1;
        assert!(candidate(r, &cur).is_none());
    }

    #[test]
    fn checks_digest_and_pe_machine() {
        use std::io::Write;
        let mut bytes = vec![0_u8; 1024];
        bytes[..2].copy_from_slice(b"MZ");
        bytes[60..64].copy_from_slice(&64_u32.to_le_bytes());
        bytes[64..68].copy_from_slice(b"PE\0\0");
        bytes[68..70].copy_from_slice(&0x8664_u16.to_le_bytes());
        bytes[86..88].copy_from_slice(&0x0002_u16.to_le_bytes());
        bytes[88..90].copy_from_slice(&0x020b_u16.to_le_bytes());
        let expected: [u8; 32] = Sha256::digest(&bytes).into();
        let mut file = NamedTempFile::new().unwrap();
        file.write_all(&bytes).unwrap();
        assert!(verify_digest(file.as_file_mut(), bytes.len() as u64, &expected).is_ok());
        assert!(verify_digest(file.as_file_mut(), bytes.len() as u64, &[0;32]).is_err());
        bytes[68..70].copy_from_slice(&0x014c_u16.to_le_bytes());
        file.as_file_mut().seek(SeekFrom::Start(0)).unwrap();
        file.write_all(&bytes).unwrap();
        let digest: [u8; 32] = Sha256::digest(&bytes).into();
        assert!(verify_digest(file.as_file_mut(), bytes.len() as u64, &digest).is_err());
    }
}
