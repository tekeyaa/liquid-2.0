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

async fn check(addr: SocketAddr, host: &'static str, path: &'static str, log: &mut String) -> Option<()> {
    let tcp = step("TCP", log, TcpStream::connect(addr)).await?;
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let config = ClientConfig::builder().with_root_certificates(roots).with_no_client_auth();
    let connector = TlsConnector::from(Arc::new(config));
    let name = ServerName::try_from(host).ok()?;
    let tls = step("TLS", log, connector.connect(name, tcp)).await?;
    let request = Request::get(path).header("Host",host).header("Connection","close")
        .body(Empty::<hyper::body::Bytes>::new()).ok()?;
    let (mut client, driver) = step("HTTP/1.1", log, http1::handshake(TokioIo::new(tls))).await?;
    let _driver = Driver(tokio::spawn(async move { let _ = driver.await; }));
    let response = step("Заголовки", log, client.send_request(request)).await?;
    let status = response.status();
    log.push_str(&format!("HTTP {}",status.as_u16()));
    if !status.is_success() { return None; }
    let mut body = response.into_body();
    let mut prefix = Vec::new();
    let jpeg = host == "i.ytimg.com";
    let size = if jpeg { 3 } else { 1 };
    log.push_str("  ");
    step("Данные",log,async {
        while prefix.len() < size {
            let frame = body.frame().await.ok_or(())?.map_err(|_| ())?;
            if let Some(data) = frame.data_ref() {
                prefix.extend_from_slice(&data[..data.len().min(size-prefix.len())]);
            }
        }
        Ok::<(),()>(())
    }).await?;
    if jpeg {
        log.push_str(if prefix == [255,216,255] { "JPEG: сигнатура есть" } else { "JPEG не подтверждён" });
    }
    Some(())
}

async fn family(addr: Option<SocketAddr>, host: &'static str, path: &'static str) -> String {
    let Some(addr) = addr else { return "нет адреса".into() };
    let mut log = String::new();
    check(addr,host,path,&mut log).await;
    log
}

pub async fn diagnose(host: &'static str, path: &'static str) -> String {
    let mut log = String::new();
    let Some(addresses) = step("DNS", &mut log, lookup_host((host,443))).await else { return log };
    let all: Vec<_> = addresses.collect();
    let (v4,v6) = tokio::join!(
        family(all.iter().copied().find(SocketAddr::is_ipv4),host,path),
        family(all.iter().copied().find(SocketAddr::is_ipv6),host,path)
    );
    format!("{log}\nIPv4 · {v4}\nIPv6 · {v6}")
}
