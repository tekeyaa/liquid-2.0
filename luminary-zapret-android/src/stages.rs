use std::{net::SocketAddr, sync::Arc, time::{Duration, Instant}};
use tokio::{net::{lookup_host, TcpStream}, time::timeout};
use tokio_rustls::{rustls::{ClientConfig, RootCertStore, pki_types::ServerName}, TlsConnector};
use hyper::{Request, client::conn::http1};
use hyper_util::rt::TokioIo;
use http_body_util::{BodyExt, Empty};

struct Driver(tokio::task::JoinHandle<()>);
impl Drop for Driver {
    fn drop(&mut self) { self.0.abort(); }
}

async fn step<T,E>(name: &str, log: &mut String, task: impl std::future::Future<Output=Result<T,E>>) -> Option<T> {
    let now = Instant::now();
    let result = timeout(Duration::from_secs(5), task).await;
    let ms = now.elapsed().as_millis();
    let (value, state) = match result {
        Ok(Ok(value)) => (Some(value), "OK"),
        Ok(Err(_)) => (None, "ошибка"),
        Err(_) => (None, "тайм-аут"),
    };
    log.push_str(&format!("{name} {state} {ms} мс  "));
    value
}

use crate::review::{Transfer, LIMIT};

async fn check(addr: SocketAddr, host: &'static str, path: &'static str, log: &mut String,
    transfer: &mut Transfer, retry: &mut bool, negotiate: bool) -> Option<()> {
    *retry = false;
    let tcp = timed("TCP", log, TcpStream::connect(addr), retry).await?;
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let mut config = ClientConfig::builder().with_root_certificates(roots).with_no_client_auth();
    if negotiate { config.alpn_protocols = vec![b"h2".to_vec(), b"http/1.1".to_vec()]; log.push_str("ALPN · "); }
    let connector = TlsConnector::from(Arc::new(config));
    let name = ServerName::try_from(host).ok()?;
    let tls = timed("TLS", log, connector.connect(name, tcp), retry).await?;
    let video = host == "interactive-examples.mdn.mozilla.net";
    let h2 = tls.get_ref().1.alpn_protocol() == Some(&b"h2"[..]);
    let mut builder = if h2 {
        log.push_str("HTTP/2 · ");
        Request::get(format!("https://{host}{path}")).version(hyper::Version::HTTP_2)
    } else {
        log.push_str("HTTP/1.1 · ");
        Request::get(path).header("Host",host).header("Connection","close")
    };
    if video {
        let start = transfer.offset();
        builder = builder.header("Accept-Encoding", "identity")
            .header("Range",format!("bytes={start}-{}",transfer.end()));
        if let Some(tag) = transfer.tag() {
            builder = builder.header("If-Range", tag);
        }
        log.push_str(&format!("С байта {start} · "));
    }
    let request = builder
        .body(Empty::<hyper::body::Bytes>::new()).ok()?;
    *retry = true;
    let (response,_driver) = if h2 {
        let (mut client, driver) = step("Клиент",log,hyper::client::conn::http2::handshake(
            hyper_util::rt::TokioExecutor::new(),TokioIo::new(tls))).await?;
        let guard = Driver(tokio::spawn(async move { let _ = driver.await; }));
        (step("Заголовки",log,client.send_request(request)).await?,guard)
    } else {
        let (mut client, driver) = step("Клиент",log,http1::handshake(TokioIo::new(tls))).await?;
        let guard = Driver(tokio::spawn(async move { let _ = driver.await; }));
        (step("Заголовки",log,client.send_request(request)).await?,guard)
    };
    *retry = false;
    let status = response.status();
    log.push_str(&format!("HTTP {}",status.as_u16()));
    if !status.is_success() { return None; }
    if video {
        let h = response.headers();
        let range = h.get("content-range").and_then(|v| v.to_str().ok()).unwrap_or("");
        let tag = h.get("etag").and_then(|v| v.to_str().ok()).unwrap_or("");
        if h.get("content-encoding").is_some_and(|v| v != "identity")
            || !transfer.accept(status.as_u16(), range, tag) {
            log.push_str(" · диапазон или версия не совпали");
            return None;
        }
    }
    let mut body = response.into_body();
    let goal = if status.as_u16() == 206 { transfer.end()+1 } else { LIMIT };
    let prefix = &mut transfer.data;
    let jpeg = host == "i.ytimg.com";
    let size = if video { goal } else if jpeg { 3 } else { 1 };
    log.push_str("  ");
    let now = Instant::now();
    *retry = true;
    while prefix.len() < size {
        match timeout(Duration::from_secs(3), body.frame()).await {
            Ok(Some(Ok(frame))) => {
                if let Some(data) = frame.data_ref() {
                    let take = data.len().min(size - prefix.len());
                    prefix.extend_from_slice(&data[..take]);
                }
            }
            Err(_) => { log.push_str("пауза >3 с"); return None; }
            _ => { log.push_str("обрыв данных"); return None; }
        }
    }
    *retry = false;
    log.push_str(&format!("Данные {} мс · ",now.elapsed().as_millis()));
    if video && prefix.len() < LIMIT {
        *retry = true;
        return None;
    }
    if video {
        log.push_str(if crate::review::mp4(prefix) { "MP4 · 64 КиБ · ftyp" } else { "MP4 не подтверждён" });
    }
    if jpeg {
        log.push_str(if prefix.as_slice() == [255,216,255] { "JPEG: сигнатура есть" } else { "JPEG не подтверждён" });
    }
    Some(())
}

async fn family(mut addresses: impl Iterator<Item=SocketAddr>, host: &'static str, path: &'static str) -> String {
    let Some(first) = addresses.next() else { return "нет адреса".into() };
    let other = addresses.find(|a| *a != first);
    let mut log = String::new();
    let mut transfer = Transfer::default();
    let video = host == "interactive-examples.mdn.mozilla.net";
    let run = async {
        for attempt in 0..if video { 6 } else { 2 } {
            let before = transfer.data.len();
            let addr = if attempt == 1 { other.unwrap_or(first) } else { first };
            if attempt != 0 {
                log.push_str(if addr != first { " → другой адрес · " } else { " → повтор · " });
            }
            let mut retry = false;
            let ok = check(addr,host,path,&mut log,&mut transfer,&mut retry,attempt > 0 && !video).await.is_some();
            if video { log.push_str(&format!(" · {} Б",transfer.data.len())); }
            if ok || !retry { break; }
            if video && !transfer.can_continue(attempt + 1,before) { break; }
        }
    };
    if timeout(Duration::from_secs(18), run).await.is_err() {
        log.push_str(&format!(" · лимит 18 с · {} Б",transfer.data.len()));
    }
    log
}

pub async fn diagnose(host: &'static str, path: &'static str) -> String {
    let mut log = String::new();
    let Some(addresses) = step("DNS", &mut log, lookup_host((host,443))).await else { return log };
    let all: Vec<_> = addresses.filter(|a| crate::review::public(a.ip())).collect();
    let (v4,v6) = tokio::join!(
        family(all.iter().copied().filter(SocketAddr::is_ipv4),host,path),
        family(all.iter().copied().filter(SocketAddr::is_ipv6),host,path)
    );
    format!("{log}\nIPv4 · {v4}\nIPv6 · {v6}")
}

async fn timed<T>(label:&str, log:&mut String, task:impl std::future::Future<Output=std::io::Result<T>>, retry:&mut bool) -> Option<T> {
    use std::io::ErrorKind;
    let now = Instant::now();
    let result = timeout(Duration::from_secs(5), task).await;
    let (value, state) = match result {
        Ok(Ok(v)) => (Some(v), "OK"),
        Err(_) => { *retry = true; (None,"тайм-аут") },
        Ok(Err(e)) => {
            *retry = matches!(e.kind(), ErrorKind::TimedOut | ErrorKind::ConnectionReset
                | ErrorKind::UnexpectedEof | ErrorKind::ConnectionAborted | ErrorKind::BrokenPipe);
            let category = match e.kind() {
                ErrorKind::TimedOut => "тайм-аут",
                ErrorKind::ConnectionReset => "сброс",
                ErrorKind::ConnectionRefused => "отказ",
                ErrorKind::UnexpectedEof => "раннее закрытие",
                ErrorKind::NetworkUnreachable => "нет маршрута к сети",
                ErrorKind::HostUnreachable => "узел недоступен",
                ErrorKind::PermissionDenied => "нет разрешения",
                _ => match e.get_ref().and_then(|e| e.downcast_ref::<tokio_rustls::rustls::Error>()) {
                    Some(tokio_rustls::rustls::Error::InvalidCertificate(_)) => "ошибка сертификата",
                    Some(tokio_rustls::rustls::Error::AlertReceived(_)) => "TLS alert",
                    Some(_) => "ошибка протокола TLS",
                    None => "ошибка ввода-вывода",
                }
            };
            (None,category)
        }
    };
    log.push_str(&format!("{label} {state} {} мс  ",now.elapsed().as_millis()));
    value
}
