//! Authenticated, deliberately restricted experimental HTTPS tunnel.
//! Not a system proxy and not yet a production Servo transport.

use crate::strategy::{fragment_initial_client_hello, Outcome, MAX_INITIAL_RECORD};
use base64::{engine::general_purpose::STANDARD, Engine};
use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::sync::{
    atomic::{AtomicU64, Ordering},
    Arc,
};
use std::time::Duration;
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::{lookup_host, TcpListener, TcpStream};
use tokio::sync::oneshot;
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::timeout;

const HEADER_LIMIT: usize = 8192;
const CONNECTION_LIMIT: usize = 8;
const AUTH_USER: &str = "luminary";
const ALLOWED: &[&str] = &[
    "example.com",
    "www.youtube.com",
    "www.instagram.com",
    "discord.com",
];

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TlsProfile {
    #[default]
    Early,
    Midpoint,
    Local,
}

impl TlsProfile {
    fn split(self, record_len: usize) -> usize {
        match self {
            Self::Early => 8,
            Self::Local => record_len.saturating_sub(5) / 3,
            Self::Midpoint => record_len.saturating_sub(5) / 2,
        }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Counters {
    pub fragmented: u64,
    pub unchanged: u64,
}

#[derive(Default)]
struct SharedCounters {
    fragmented: AtomicU64,
    unchanged: AtomicU64,
}

pub struct ProbeTunnel {
    address: SocketAddr,
    password: String,
    stop: Option<oneshot::Sender<()>>,
    worker: Option<JoinHandle<()>>,
    counters: Arc<SharedCounters>,
}

impl ProbeTunnel {
    /// Start a temporary loopback-only listener, with random credentials.
    pub async fn start() -> io::Result<Self> {
        Self::start_with_profile(TlsProfile::Early).await
    }

    pub async fn start_with_profile(profile: TlsProfile) -> io::Result<Self> {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).await?;
        let address = listener.local_addr()?;
        let mut entropy = [0u8; 32];
        getrandom::getrandom(&mut entropy)
            .map_err(|_| io::Error::other("secure randomness unavailable"))?;
        let password = STANDARD.encode(entropy);
        let auth = format!(
            "Basic {}",
            STANDARD.encode(format!("{AUTH_USER}:{password}"))
        );
        let (stop, stop_rx) = oneshot::channel();
        let counters = Arc::new(SharedCounters::default());
        let worker = tokio::spawn(run(listener, stop_rx, auth, Arc::clone(&counters), profile));
        Ok(Self {
            address,
            password,
            stop: Some(stop),
            worker: Some(worker),
            counters,
        })
    }

    pub fn endpoint(&self) -> SocketAddr {
        self.address
    }

    /// Session-only credentials. Never write these to a file or log.
    pub fn credentials(&self) -> (&'static str, &str) {
        (AUTH_USER, &self.password)
    }

    pub fn running(&self) -> bool {
        self.worker.as_ref().is_some_and(|task| !task.is_finished())
    }

    /// The caller keeps this proxy inside the test client; never print its credentials.
    pub fn proxy(&self) -> Result<reqwest::Proxy, reqwest::Error> {
        reqwest::Proxy::https(format!("http://{}", self.address))
            .map(|proxy| proxy.basic_auth(AUTH_USER, &self.password))
    }

    pub fn counters(&self) -> Counters {
        Counters {
            fragmented: self.counters.fragmented.load(Ordering::Relaxed),
            unchanged: self.counters.unchanged.load(Ordering::Relaxed),
        }
    }

    pub async fn stop(mut self) -> io::Result<()> {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(worker) = self.worker.take() {
            worker
                .await
                .map_err(|_| io::Error::other("tunnel worker failed"))?;
        }
        Ok(())
    }
}

impl Drop for ProbeTunnel {
    fn drop(&mut self) {
        if let Some(stop) = self.stop.take() {
            let _ = stop.send(());
        }
        if let Some(worker) = self.worker.take() {
            worker.abort();
        }
    }
}

async fn run(
    listener: TcpListener,
    mut stop: oneshot::Receiver<()>,
    auth: String,
    counters: Arc<SharedCounters>,
    profile: TlsProfile,
) {
    let mut tasks = JoinSet::new();
    let limit = if profile == TlsProfile::Local {
        64
    } else {
        CONNECTION_LIMIT
    };
    loop {
        tokio::select! {
            biased;
            _ = &mut stop => break,
            _ = tasks.join_next(), if !tasks.is_empty() => {},
            accepted = listener.accept() => {
                match accepted {
                    Ok((socket, peer)) if peer.ip().is_loopback() && tasks.len() < limit => {
                        let auth = auth.clone();
                        let counters = Arc::clone(&counters);
                        tasks.spawn(async move {
                            let session = serve(socket, &auth, &counters, profile);
                            if profile == TlsProfile::Local {
                                let _ = session.await;
                            } else {
                                let _ = timeout(Duration::from_secs(30), session).await;
                            }
                        });
                    }
                    Ok(_) => {}
                    Err(_) => break,
                }
            },
        }
    }
    tasks.abort_all();
    while tasks.join_next().await.is_some() {}
}

fn invalid(message: &'static str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, message)
}

async fn read_header(stream: &mut TcpStream) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::with_capacity(1024);
    let mut block = [0; 1024];
    loop {
        let n = stream.read(&mut block).await?;
        if n == 0 {
            return Err(invalid("incomplete CONNECT request"));
        }
        bytes.extend_from_slice(&block[..n]);
        if bytes.len() > HEADER_LIMIT {
            return Err(invalid("CONNECT request too large"));
        }
        if let Some(i) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            if i + 4 != bytes.len() {
                return Err(invalid("unexpected bytes before CONNECT response"));
            }
            return Ok(bytes);
        }
    }
}

#[derive(Debug, Eq, PartialEq)]
enum Rejection {
    BadRequest,
    Authentication,
    Forbidden,
}

fn service_host(host: &str) -> bool {
    const SERVICES: &[&str] = &[
        "youtube.com",
        "youtu.be",
        "googlevideo.com",
        "ytimg.com",
        "ggpht.com",
        "gstatic.com",
        "youtubei.googleapis.com",
        "googleusercontent.com",
        "instagram.com",
        "cdninstagram.com",
        "fbcdn.net",
        "discord.com",
        "discord.gg",
        "discordapp.com",
        "discordapp.net",
        "discord.media",
    ];
    host.len() <= 253
        && host.split('.').all(|label| {
            (1..=63).contains(&label.len())
                && !label.starts_with('-')
                && !label.ends_with('-')
                && label
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'-')
        })
        && SERVICES.iter().any(|&domain| {
            host == domain || host.strip_suffix(domain).is_some_and(|p| p.ends_with('.'))
        })
}

fn parse_connect<'a>(header: &'a [u8], auth: &str, local: bool) -> Result<&'a str, Rejection> {
    let header = std::str::from_utf8(header).map_err(|_| Rejection::BadRequest)?;
    let header = header
        .strip_suffix("\r\n\r\n")
        .ok_or(Rejection::BadRequest)?;
    let mut lines = header.split("\r\n");
    let mut words = lines.next().ok_or(Rejection::BadRequest)?.split(' ');
    let method = words.next().ok_or(Rejection::BadRequest)?;
    let authority = words.next().ok_or(Rejection::BadRequest)?;
    let version = words.next().ok_or(Rejection::BadRequest)?;
    if method != "CONNECT" || version != "HTTP/1.1" || words.next().is_some() {
        return Err(Rejection::BadRequest);
    }
    let host = authority.strip_suffix(":443").ok_or(Rejection::Forbidden)?;
    if !(ALLOWED.contains(&host) || local && service_host(host)) {
        return Err(Rejection::Forbidden);
    }

    let mut authorized = false;
    let mut seen_host = false;
    for line in lines {
        let (name, value) = line.split_once(':').ok_or(Rejection::BadRequest)?;
        let value = value.trim();
        if name.eq_ignore_ascii_case("proxy-authorization") {
            if authorized || value != auth {
                return Err(Rejection::Authentication);
            }
            authorized = true;
        } else if name.eq_ignore_ascii_case("host") {
            if seen_host || value != authority {
                return Err(Rejection::BadRequest);
            }
            seen_host = true;
        } else if name.eq_ignore_ascii_case("content-length")
            || name.eq_ignore_ascii_case("transfer-encoding")
        {
            return Err(Rejection::BadRequest);
        }
    }
    if !authorized {
        return Err(Rejection::Authentication);
    }
    Ok(host)
}

fn public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(ip) => public_v4(ip),
        IpAddr::V6(ip) => public_v6(ip),
    }
}

fn public_v4(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_documentation()
        || a == 0
        || a >= 224
        || (a == 100 && (64..=127).contains(&b))
        || (a == 169 && b == 254)
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 88 && c == 99)
        || (a == 198 && (b == 18 || b == 19)))
}

fn public_v6(ip: Ipv6Addr) -> bool {
    let [a, b, ..] = ip.segments();
    // Conservative global unicast subset; exclude transition/special prefixes.
    (0x2000..=0x3fff).contains(&a)
        && a != 0x2002
        && !(a == 0x2001 && (b < 0x0200 || b == 0x0db8))
        && !(a == 0x3fff && b < 0x1000)
}

async fn connect_public(host: &str) -> io::Result<TcpStream> {
    let addresses = timeout(Duration::from_secs(5), lookup_host((host, 443)))
        .await
        .map_err(|_| invalid("DNS timeout"))??;
    // Connect to the checked numeric address, not a second name resolution.
    for address in addresses.filter(|a| public_ip(a.ip())).take(8) {
        if let Ok(Ok(stream)) = timeout(Duration::from_secs(2), TcpStream::connect(address)).await {
            return Ok(stream);
        }
    }
    Err(invalid("no supported public destination reachable"))
}

async fn serve(
    mut client: TcpStream,
    auth: &str,
    counters: &SharedCounters,
    profile: TlsProfile,
) -> io::Result<()> {
    let header = timeout(Duration::from_secs(3), read_header(&mut client))
        .await
        .map_err(|_| invalid("CONNECT timeout"))??;
    let host = match parse_connect(&header, auth, profile == TlsProfile::Local) {
        Ok(host) => host,
        Err(reason) => {
            let response = match reason {
                Rejection::BadRequest => "HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n",
                Rejection::Authentication => "HTTP/1.1 407 Proxy Authentication Required\r\nProxy-Authenticate: Basic realm=\"Luminary probe\"\r\nConnection: close\r\n\r\n",
                Rejection::Forbidden => "HTTP/1.1 403 Forbidden\r\nConnection: close\r\n\r\n",
            };
            client.write_all(response.as_bytes()).await?;
            return Ok(());
        }
    };
    let mut upstream = match connect_public(host).await {
        Ok(upstream) => upstream,
        Err(_) => {
            client
                .write_all(b"HTTP/1.1 502 Bad Gateway\r\nConnection: close\r\n\r\n")
                .await?;
            return Ok(());
        }
    };
    client
        .write_all(b"HTTP/1.1 200 Connection Established\r\n\r\n")
        .await?;
    timeout(
        Duration::from_secs(10),
        forward_initial_tls(&mut client, &mut upstream, counters, profile),
    )
    .await
    .map_err(|_| invalid("TLS start timeout"))??;
    tokio::io::copy_bidirectional(&mut client, &mut upstream).await?;
    Ok(())
}

async fn forward_initial_tls<R, W>(
    client: &mut R,
    upstream: &mut W,
    counters: &SharedCounters,
    profile: TlsProfile,
) -> io::Result<()>
where
    R: AsyncRead + Unpin,
    W: AsyncWrite + Unpin,
{
    // Only the first complete, initial TLS record is considered. Read exactly
    // the required prefix, then transfer everything else without rewriting.
    let mut prefix = vec![0; 5];
    client.read_exact(&mut prefix).await?;
    let outcome = match fragment_initial_client_hello(&prefix, 8) {
        Outcome::NeedMore(required) if required <= MAX_INITIAL_RECORD => {
            prefix.resize(required, 0);
            client.read_exact(&mut prefix[5..]).await?;
            fragment_initial_client_hello(&prefix, profile.split(prefix.len()))
        }
        result => result,
    };
    match outcome {
        Outcome::Fragmented { bytes, consumed } if consumed == prefix.len() => {
            upstream.write_all(&bytes).await?;
            counters.fragmented.fetch_add(1, Ordering::Relaxed);
        }
        _ => {
            upstream.write_all(&prefix).await?;
            counters.unchanged.fetch_add(1, Ordering::Relaxed);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn restricts_authentication_and_domains() {
        let good = b"CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\nProxy-Authorization: Basic sample\r\n\r\n";
        assert_eq!(
            parse_connect(good, "Basic sample", false),
            Ok("example.com")
        );
        assert_eq!(
            parse_connect(good, "Basic different", false),
            Err(Rejection::Authentication)
        );
        assert_eq!(
            parse_connect(
                b"CONNECT localhost:443 HTTP/1.1\r\n\r\n",
                "Basic sample",
                false
            ),
            Err(Rejection::Forbidden)
        );
    }

    #[test]
    fn limits_service_suffixes() {
        assert!(service_host("r1.googlevideo.com"));
        assert!(service_host("gateway.discord.gg"));
        assert!(service_host("cdninstagram.com"));
        for bad in [
            "evilyoutube.com",
            "youtube.com.invalid",
            ".youtube.com",
            "user@youtube.com",
            "a..discord.com",
            "localhost",
        ] {
            assert!(!service_host(bad));
        }
    }

    #[test]
    fn profiles_produce_distinct_valid_offsets() {
        assert_eq!(TlsProfile::Early.split(101), 8);
        assert_eq!(TlsProfile::Midpoint.split(101), 48);
    }

    #[test]
    fn rejects_special_purpose_addresses() {
        for addr in [
            "127.0.0.1",
            "10.0.0.1",
            "169.254.169.254",
            "100.64.1.1",
            "192.168.1.2",
            "224.0.0.1",
            "::1",
            "::ffff:127.0.0.1",
            "fc00::1",
            "fe80::1",
            "2001:db8::1",
        ] {
            assert!(!public_ip(addr.parse().unwrap()), "{addr}");
        }
        assert!(public_ip("93.184.215.14".parse().unwrap()));
        assert!(public_ip("2606:4700::1111".parse().unwrap()));
    }

    #[tokio::test]
    async fn forwards_reframed_hello_and_leaves_following_bytes() {
        let (mut client_writer, mut client_reader) = tokio::io::duplex(128);
        let (mut upstream_writer, mut upstream_reader) = tokio::io::duplex(128);
        let mut original = vec![22, 3, 1, 0, 45, 1, 0, 0, 41];
        original.extend_from_slice(&[0x42; 41]);
        let tail = [23, 3, 3, 0, 1, 99];
        client_writer.write_all(&original).await.unwrap();
        client_writer.write_all(&tail).await.unwrap();
        let counters = SharedCounters::default();
        forward_initial_tls(
            &mut client_reader,
            &mut upstream_writer,
            &counters,
            TlsProfile::Early,
        )
        .await
        .unwrap();
        let mut forwarded = vec![0; original.len() + 5];
        upstream_reader.read_exact(&mut forwarded).await.unwrap();
        let expected = fragment_initial_client_hello(&original, 8);
        match expected {
            Outcome::Fragmented { bytes, consumed } => {
                assert_eq!(consumed, original.len());
                assert_eq!(forwarded, bytes);
            }
            other => panic!("unexpected outcome: {other:?}"),
        }
        let mut trailing = [0; 6];
        client_reader.read_exact(&mut trailing).await.unwrap();
        assert_eq!(trailing, tail);
        assert_eq!(counters.fragmented.load(Ordering::Relaxed), 1);
    }

    #[tokio::test]
    async fn rejects_unauthorized_loopback_connection_and_stops() {
        let tunnel = ProbeTunnel::start().await.unwrap();
        let addr = tunnel.address;
        let mut client = TcpStream::connect(addr).await.unwrap();
        client
            .write_all(b"CONNECT example.com:443 HTTP/1.1\r\nHost: example.com:443\r\n\r\n")
            .await
            .unwrap();
        let mut response = Vec::new();
        client.read_to_end(&mut response).await.unwrap();
        assert!(response.starts_with(b"HTTP/1.1 407"));
        tunnel.stop().await.unwrap();
        assert!(TcpStream::connect(addr).await.is_err());
    }
}
