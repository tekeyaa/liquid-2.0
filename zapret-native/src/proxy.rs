//! Loopback-only TCP/HTTP/SOCKS5 relay; no system proxy changes here.
use bytes::Bytes;
use http_body_util::{BodyExt, Empty, Full, combinators::BoxBody};
use hyper::{Method, Request, Response, StatusCode, body::Incoming, header, service::service_fn};
use hyper_util::{client::legacy::{Client, connect::HttpConnector}, rt::{TokioExecutor, TokioIo}};
use std::{io, net::{IpAddr, Ipv4Addr, SocketAddr}, sync::{Arc, atomic::{AtomicU64, AtomicUsize, Ordering}, mpsc}, time::Duration};
use tokio::{io::{AsyncReadExt, AsyncWriteExt}, net::{TcpListener, TcpStream, UdpSocket}, task::JoinSet};
use tokio_util::sync::CancellationToken;

pub const PORT: u16 = 17890;
pub const ADDRESS: &str = "127.0.0.1:17890";
const MAX_CONNECTIONS: usize = 128;
const MAX_UDP_DESTINATIONS: usize = 64;
const TIMEOUT: Duration = Duration::from_secs(12);

#[derive(Default)]
pub struct Metrics {
    rx: AtomicU64,
    tx: AtomicU64,
    active: AtomicUsize,
    accepted: AtomicU64,
}

#[derive(Clone, Copy, Default)]
pub struct Sample {
    pub rx: u64,
    pub tx: u64,
    pub active: usize,
    pub accepted: u64,
}
impl Metrics {
    pub fn snapshot(&self) -> Sample {
        Sample { rx: self.rx.load(Ordering::Relaxed), tx: self.tx.load(Ordering::Relaxed),
            active: self.active.load(Ordering::Relaxed), accepted: self.accepted.load(Ordering::Relaxed) }
    }
}

#[derive(Debug)]
pub enum Event { Started, Stopped, Error(String) }

pub struct Service {
    cancel: CancellationToken,
    pub metrics: Arc<Metrics>,
}
impl Service {
    pub fn start(events: mpsc::Sender<Event>) -> io::Result<Self> {
        let cancel = CancellationToken::new();
        let metrics = Arc::new(Metrics::default());
        let c = cancel.clone();
        let m = metrics.clone();
        std::thread::Builder::new().name("luminary-proxy".into()).spawn(move || {
            let result = tokio::runtime::Builder::new_multi_thread().worker_threads(2).enable_all().build()
                .and_then(|rt| rt.block_on(serve(c, m, &events)));
            if let Err(e) = result { let _ = events.send(Event::Error(e.to_string())); }
            let _ = events.send(Event::Stopped);
        })?;
        Ok(Self { cancel, metrics })
    }
    pub fn stop(&self) { self.cancel.cancel(); }
}
impl Drop for Service { fn drop(&mut self) { self.cancel.cancel(); } }

async fn serve(cancel: CancellationToken, metrics: Arc<Metrics>, events: &mpsc::Sender<Event>) -> io::Result<()> {
    let listener = TcpListener::bind(ADDRESS).await.map_err(|e| {
        if e.kind() == io::ErrorKind::AddrInUse {
            io::Error::new(e.kind(), "Порт 17890 занят. Закрой предыдущий экземпляр Luminary через трей либо освободи порт.")
        } else { e }
    })?;
    let _ = events.send(Event::Started);
    let mut connector = HttpConnector::new();
    connector.set_connect_timeout(Some(TIMEOUT));
    let client = Client::builder(TokioExecutor::new()).build::<_, Incoming>(connector);
    let mut jobs = JoinSet::new();
    loop {
        tokio::select! {
            _ = cancel.cancelled() => break,
            Some(_) = jobs.join_next(), if !jobs.is_empty() => {},
            connection = listener.accept(), if jobs.len() < MAX_CONNECTIONS => {
                let (stream, _) = connection?;
                metrics.accepted.fetch_add(1, Ordering::Relaxed);
                let m = metrics.clone();
                let c = cancel.clone();
                let http = client.clone();
                jobs.spawn(async move {
                    let _guard = Active::new(m.clone());
                    tokio::select! { _ = c.cancelled() => {}, _ = handle(stream, m, c.clone(), http) => {} }
                });
            }
        }
    }
    jobs.shutdown().await;
    Ok(())
}
struct Active(Arc<Metrics>);
impl Active { fn new(m: Arc<Metrics>) -> Self { m.active.fetch_add(1,Ordering::Relaxed); Self(m) } }
impl Drop for Active { fn drop(&mut self) { self.0.active.fetch_sub(1, Ordering::Relaxed); } }

type HttpClient = Client<HttpConnector, Incoming>;
type Body = BoxBody<Bytes, hyper::Error>;
fn reply(code: StatusCode, body: &'static str) -> Response<Body> {
    let mut r = Response::new(Full::new(Bytes::from_static(body.as_bytes())).map_err(|never| match never {}).boxed());
    *r.status_mut() = code; r
}
fn empty() -> Response<Body> { Response::new(Empty::<Bytes>::new().map_err(|never| match never {}).boxed()) }

async fn handle(stream: TcpStream, metrics: Arc<Metrics>, cancel: CancellationToken, client: HttpClient) -> io::Result<()> {
    let mut first = [0;1];
    let n = tokio::time::timeout(TIMEOUT, stream.peek(&mut first)).await.map_err(|_| io::ErrorKind::TimedOut)??;
    if n == 0 { return Ok(()); }
    if first[0] == 5 { return socks(stream, metrics, cancel).await; }
    let service = service_fn(move |request| http(request, client.clone(), metrics.clone(), cancel.clone()));
    let mut builder = hyper::server::conn::http1::Builder::new();
    builder.keep_alive(false);
    builder.serve_connection(TokioIo::new(stream), service).with_upgrades().await.map_err(io::Error::other)
}

fn allowed_port(port:u16)->bool { port != 0 && port != PORT }
async fn connect(host: &str, port:u16)->io::Result<TcpStream> {
    if !allowed_port(port) || host.is_empty() { return Err(io::Error::new(io::ErrorKind::InvalidInput,"invalid destination")); }
    tokio::time::timeout(TIMEOUT, TcpStream::connect((host,port))).await.map_err(|_| io::ErrorKind::TimedOut)?
}
fn strip(headers:&mut header::HeaderMap) {
    let named: Vec<_> = headers.get_all(header::CONNECTION).iter()
        .filter_map(|v| v.to_str().ok()).flat_map(|v| v.split(','))
        .filter_map(|v| header::HeaderName::from_bytes(v.trim().as_bytes()).ok()).collect();
    for n in named { headers.remove(n); }
    for n in ["connection","proxy-connection","keep-alive","proxy-authenticate","proxy-authorization","te","trailer","transfer-encoding","upgrade"] { headers.remove(n); }
}
async fn http(mut req: Request<Incoming>, client: HttpClient, metrics: Arc<Metrics>, cancel: CancellationToken)
    -> Result<Response<Body>, std::convert::Infallible> {
    if req.method() == Method::CONNECT {
        let Some(authority) = req.uri().authority() else { return Ok(reply(StatusCode::BAD_REQUEST,"Invalid destination")); };
        let Some(port) = authority.port_u16() else { return Ok(reply(StatusCode::BAD_REQUEST,"Port required")); };
        let host = authority.host().trim_matches(['[',']']).to_owned();
        let Ok(mut upstream) = connect(&host,port).await else { return Ok(reply(StatusCode::BAD_GATEWAY,"Connection failed")); };
        let upgrade = hyper::upgrade::on(&mut req);
        tokio::spawn(async move {
            let _guard = Active::new(metrics.clone());
            tokio::select! { _ = cancel.cancelled()=>{}, _ = async {
                if let Ok(Ok(stream)) = tokio::time::timeout(TIMEOUT, upgrade).await {
                    let mut stream = TokioIo::new(stream);
                    relay(&mut stream,&mut upstream,metrics.clone()).await;
                }
            }=>{} }
        });
        return Ok(empty());
    }
    if req.uri().scheme_str() != Some("http") || req.uri().host().is_none()
        || !allowed_port(req.uri().port_u16().unwrap_or(80)) {
        return Ok(reply(StatusCode::BAD_REQUEST,"Absolute HTTP URL required"));
    }
    strip(req.headers_mut());
    match tokio::time::timeout(Duration::from_secs(45),client.request(req)).await {
        Ok(Ok(mut response)) => { strip(response.headers_mut()); Ok(response.map(BodyExt::boxed)) }
        _ => Ok(reply(StatusCode::BAD_GATEWAY,"Request failed"))
    }
}
async fn relay<A: tokio::io::AsyncRead + tokio::io::AsyncWrite + Unpin>(
    a:&mut A,b:&mut TcpStream,m:Arc<Metrics>) {
    let (mut ar,mut aw)=tokio::io::split(a);
    let (mut br,mut bw)=b.split();
    let up=async { let mut buf=[0u8;16384]; loop { let n=ar.read(&mut buf).await?; if n==0 {break;} bw.write_all(&buf[..n]).await?;m.tx.fetch_add(n as u64,Ordering::Relaxed); } bw.shutdown().await };
    let down=async { let mut buf=[0u8;16384]; loop { let n=br.read(&mut buf).await?; if n==0 {break;} aw.write_all(&buf[..n]).await?;m.rx.fetch_add(n as u64,Ordering::Relaxed); } aw.shutdown().await };
    let _ = tokio::try_join!(up,down);
}

async fn address_from(stream:&mut TcpStream, kind:u8)->io::Result<(String,u16)> {
    let host=match kind {
        1=>{ let mut ip=[0;4]; stream.read_exact(&mut ip).await?; IpAddr::from(ip).to_string() },
        4=>{ let mut ip=[0;16];stream.read_exact(&mut ip).await?;IpAddr::from(ip).to_string() },
        3=>{ let n=stream.read_u8().await? as usize; if n==0 {return Err(io::ErrorKind::InvalidData.into());}
            let mut data=vec![0;n];stream.read_exact(&mut data).await?;String::from_utf8(data).map_err(io::Error::other)? },
        _=>return Err(io::ErrorKind::InvalidData.into())
    };
    Ok((host,stream.read_u16().await?))
}
async fn socks_handshake(stream:&mut TcpStream)->io::Result<(u8,String,u16)> {
    if stream.read_u8().await?!=5{return Err(io::ErrorKind::InvalidData.into());}
    let n=stream.read_u8().await? as usize;
    let mut methods=vec![0;n];stream.read_exact(&mut methods).await?;
    if !methods.contains(&0){stream.write_all(&[5,255]).await?;return Err(io::ErrorKind::PermissionDenied.into());}
    stream.write_all(&[5,0]).await?;
    let mut header=[0;4];stream.read_exact(&mut header).await?;
    if header[0]!=5 || header[2]!=0{return Err(io::ErrorKind::InvalidData.into());}
    let (host,port)=address_from(stream,header[3]).await?;
    Ok((header[1],host,port))
}
async fn socks(mut stream:TcpStream,metrics:Arc<Metrics>,cancel:CancellationToken)->io::Result<()> {
    let (command,host,port)=tokio::time::timeout(TIMEOUT,socks_handshake(&mut stream)).await.map_err(|_| io::ErrorKind::TimedOut)??;
    if command==1 {
        match connect(&host,port).await {
            Ok(mut target)=>{stream.write_all(&[5,0,0,1,0,0,0,0,0,0]).await?;relay(&mut stream,&mut target,metrics).await;},
            Err(_)=>stream.write_all(&[5,5,0,1,0,0,0,0,0,0]).await?,
        }
    } else if command==3 {
        udp(stream,host,port,metrics,cancel).await?;
    } else {stream.write_all(&[5,7,0,1,0,0,0,0,0,0]).await?;}
    Ok(())
}
fn datagram(data:&[u8])->Option<(String,u16,&[u8])>{
    if data.get(..3)? != [0,0,0] {return None;}
    let kind=*data.get(3)?;
    let (host,end)=match kind{
        1=>{let b:[u8;4]=data.get(4..8)?.try_into().ok()?;(IpAddr::from(b).to_string(),8)},
        4=>{let b:[u8;16]=data.get(4..20)?.try_into().ok()?;(IpAddr::from(b).to_string(),20)},
        3=>{let n=*data.get(4)? as usize;if n==0{return None;}(std::str::from_utf8(data.get(5..5+n)?).ok()?.to_owned(),5+n)},
        _=>return None};
    let p=u16::from_be_bytes(data.get(end..end+2)?.try_into().ok()?);
    if !allowed_port(p){return None;}Some((host,p,data.get(end+2..)?))
}
fn encode_datagram(from:SocketAddr,data:&[u8])->Vec<u8>{
    let mut out=vec![0,0,0]; match from.ip(){IpAddr::V4(ip)=>{out.push(1);out.extend(ip.octets());},IpAddr::V6(ip)=>{out.push(4);out.extend(ip.octets());}}
    out.extend(from.port().to_be_bytes());out.extend(data);out
}
async fn udp(mut stream:TcpStream,host:String,port:u16,metrics:Arc<Metrics>,cancel:CancellationToken)->io::Result<()>{
    let peer=stream.peer_addr()?.ip();
    if !peer.is_loopback() || !host.parse::<IpAddr>().is_ok_and(|v|v.is_unspecified()||v==peer) {
        stream.write_all(&[5,1,0,1,0,0,0,0,0,0]).await?;return Ok(());
    }
    let local=UdpSocket::bind((Ipv4Addr::LOCALHOST,0)).await?;
    let p=local.local_addr()?.port();
    stream.write_all(&[5,0,0,1,127,0,0,1,(p>>8) as u8,p as u8]).await?;
    let upstream=UdpSocket::bind("0.0.0.0:0").await?;
    let upstream6=UdpSocket::bind("[::]:0").await.ok();
    let mut remote=std::collections::HashSet::new();
    let mut client=if port==0{None}else{Some(SocketAddr::new(peer,port))};
    let mut input=vec![0;65535];let mut output=vec![0;65535];let mut output6=vec![0;65535];let mut control=[0u8;1];
    loop{
        tokio::select!{
            _=cancel.cancelled()=>break,
            _=stream.read(&mut control)=>break,
            r=local.recv_from(&mut input)=>{
                let (n,sender)=r?;
                if sender.ip()!=peer || client.is_some_and(|x|x!=sender){continue;}
                let Some((host,port,body))=datagram(&input[..n]) else{continue;};
                let Ok(Ok(mut addresses))=tokio::time::timeout(Duration::from_secs(3),tokio::net::lookup_host((host.as_str(),port))).await else{continue;};
                let Some(target)=addresses.find(|a| !a.ip().is_unspecified() && !a.ip().is_multicast() && !(a.ip().is_loopback()&&a.port()==p)) else{continue;};
                if !remote.contains(&target)&&remote.len()>=MAX_UDP_DESTINATIONS{continue;}
                let socket=match target {SocketAddr::V4(_)=>&upstream,SocketAddr::V6(_)=>match &upstream6{Some(s)=>s,None=>continue}};
                client=Some(sender);remote.insert(target);
                if let Ok(n)=socket.send_to(body,target).await{metrics.tx.fetch_add(n as u64,Ordering::Relaxed);}
            },
            r=upstream.recv_from(&mut output)=>{
                let (n,from)=r?;if remote.contains(&from){if let Some(to)=client{let packet=encode_datagram(from,&output[..n]); if local.send_to(&packet,to).await.is_ok(){metrics.rx.fetch_add(n as u64,Ordering::Relaxed);}}}
            },
            r=async{match &upstream6{Some(s)=>s.recv_from(&mut output6).await,None=>std::future::pending().await}}=>{
                let (n,from)=r?;if remote.contains(&from){if let Some(to)=client{let packet=encode_datagram(from,&output6[..n]); if local.send_to(&packet,to).await.is_ok(){metrics.rx.fetch_add(n as u64,Ordering::Relaxed);}}}
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests{
    use super::*;
    #[test]fn datagrams(){let addr:SocketAddr="127.0.0.1:1234".parse().unwrap();let packet=encode_datagram(addr,b"abc");assert_eq!(datagram(&packet),Some(("127.0.0.1".into(),1234,b"abc".as_slice())));assert!(datagram(&[0,0,1,1]).is_none());}
    #[test]fn reserved_port(){assert!(!allowed_port(PORT));assert!(!allowed_port(0));assert!(allowed_port(443));}
    #[tokio::test]async fn socks_loopback(){
        let target=TcpListener::bind("127.0.0.1:0").await.unwrap();let dest=target.local_addr().unwrap();
        let server=TcpListener::bind("127.0.0.1:0").await.unwrap();let addr=server.local_addr().unwrap();
        let job=tokio::spawn(async move{let(s,_)=server.accept().await.unwrap();socks(s,Arc::new(Metrics::default()),CancellationToken::new()).await.unwrap();});
        let echo=tokio::spawn(async move{let(mut s,_)=target.accept().await.unwrap();let mut b=[0;4];s.read_exact(&mut b).await.unwrap();s.write_all(&b).await.unwrap();});
        let mut c=TcpStream::connect(addr).await.unwrap();c.write_all(&[5,1,0]).await.unwrap();let mut b=[0;2];c.read_exact(&mut b).await.unwrap();assert_eq!(b,[5,0]);
        let mut req=vec![5,1,0,1,127,0,0,1];req.extend(dest.port().to_be_bytes());c.write_all(&req).await.unwrap();let mut resp=[0;10];c.read_exact(&mut resp).await.unwrap();assert_eq!(resp[1],0);
        c.write_all(b"ping").await.unwrap();let mut out=[0;4];c.read_exact(&mut out).await.unwrap();assert_eq!(&out,b"ping");drop(c);echo.await.unwrap();job.await.unwrap();
    }

    #[test]
    fn actual_service_http_connect_udp_and_port_release(){
        use std::{io::{Read,Write},net::{TcpListener as StdListener,TcpStream as StdStream,UdpSocket as StdUdp},thread};
        let (tx,rx)=mpsc::channel();
        let service=Service::start(tx).unwrap();
        assert!(matches!(rx.recv_timeout(Duration::from_secs(5)).unwrap(),Event::Started));
        let target=StdListener::bind("127.0.0.1:0").unwrap();
        let destination=target.local_addr().unwrap();
        let echo=thread::spawn(move||{
            let(mut socket,_)=target.accept().unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut payload=[0;4];socket.read_exact(&mut payload).unwrap();socket.write_all(&payload).unwrap();
        });
        let mut tunnel=StdStream::connect(ADDRESS).unwrap();
        tunnel.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        tunnel.write_all(format!("CONNECT {destination} HTTP/1.1\r\nHost: {destination}\r\n\r\n").as_bytes()).unwrap();
        let mut hdr=Vec::new();
        while !hdr.ends_with(b"\r\n\r\n")&&hdr.len()<4096{let mut b=[0];tunnel.read_exact(&mut b).unwrap();hdr.push(b[0]);}
        assert!(String::from_utf8_lossy(&hdr).starts_with("HTTP/1.1 200"));
        tunnel.write_all(b"test").unwrap();let mut result=[0;4];tunnel.read_exact(&mut result).unwrap();assert_eq!(&result,b"test");drop(tunnel);echo.join().unwrap();
        // A plain HTTP absolute URI must also reach the upstream server.
        let http=StdListener::bind("127.0.0.1:0").unwrap();let dest=http.local_addr().unwrap();
        let http_job=thread::spawn(move||{
            let(mut socket,_)=http.accept().unwrap();
            socket.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            let mut headers=Vec::new();
            while !headers.ends_with(b"\r\n\r\n")&&headers.len()<4096{let mut b=[0];socket.read_exact(&mut b).unwrap();headers.push(b[0]);}
            assert!(String::from_utf8_lossy(&headers).starts_with("GET /check HTTP/1.1"));
            socket.write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\nConnection: close\r\n\r\nOK").unwrap();
        });
        let mut http_client=StdStream::connect(ADDRESS).unwrap();http_client.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        http_client.write_all(format!("GET http://{dest}/check HTTP/1.1\r\nHost: {dest}\r\nConnection: close\r\n\r\n").as_bytes()).unwrap();
        let mut body=Vec::new();http_client.read_to_end(&mut body).unwrap();assert!(body.ends_with(b"OK"));http_job.join().unwrap();
        let udp=StdUdp::bind("127.0.0.1:0").unwrap();let dest=udp.local_addr().unwrap();
        udp.set_read_timeout(Some(Duration::from_secs(3))).unwrap();let echo=thread::spawn(move||{let mut b=[0;16];let(n,from)=udp.recv_from(&mut b).unwrap();udp.send_to(&b[..n],from).unwrap();});
        let mut control=StdStream::connect(ADDRESS).unwrap();control.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        control.write_all(&[5,1,0]).unwrap();let mut method=[0;2];control.read_exact(&mut method).unwrap();assert_eq!(method,[5,0]);
        control.write_all(&[5,3,0,1,0,0,0,0,0,0]).unwrap();let mut reply=[0;10];control.read_exact(&mut reply).unwrap();assert_eq!(reply[1],0);
        let relay=SocketAddr::new(Ipv4Addr::LOCALHOST.into(),u16::from_be_bytes([reply[8],reply[9]]));
        let client=StdUdp::bind("127.0.0.1:0").unwrap();client.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
        client.send_to(&encode_datagram(dest,b"udp"),relay).unwrap();let mut output=[0;64];let(n,_)=client.recv_from(&mut output).unwrap();
        let (_,port,body)=datagram(&output[..n]).unwrap();assert_eq!(port,dest.port());assert_eq!(body,b"udp");drop(control);echo.join().unwrap();
        for _ in 0..20 {let stats=service.metrics.snapshot();if stats.rx>=7&&stats.tx>=7{break;}thread::sleep(Duration::from_millis(10));}
        let stats=service.metrics.snapshot();assert!(stats.rx>=7&&stats.tx>=7);
        // The second instance must report a conflict, not steal the listener.
        let (tx2,rx2)=mpsc::channel();let duplicate=Service::start(tx2).unwrap();
        assert!(matches!(rx2.recv_timeout(Duration::from_secs(5)).unwrap(),Event::Error(_)));drop(duplicate);
        service.stop();assert!(matches!(rx.recv_timeout(Duration::from_secs(5)).unwrap(),Event::Stopped));
        assert!(StdListener::bind(ADDRESS).is_ok());
    }
}
