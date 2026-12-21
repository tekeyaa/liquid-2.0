//! Command-line HTTPS diagnostic. It does not configure the system proxy.

#[path = "probe/adaptive.rs"]
mod adaptive;
#[path = "probe/local.rs"]
mod local;

use luminary_zapret::transport::ProbeTunnel;
use reqwest::{redirect::Policy, Client, ClientBuilder};
use std::time::{Duration, Instant};

const SITES: &[(&str, &str)] = &[
    ("Example", "https://example.com/"),
    ("YouTube", "https://www.youtube.com/"),
    ("Instagram", "https://www.instagram.com/"),
];

fn client_builder() -> ClientBuilder {
    Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(20))
        .user_agent("Luminary-Zapret-Probe/0.1")
}

async fn check(client: &Client, url: &str) -> String {
    let start = Instant::now();
    match client.get(url).send().await {
        Ok(response) => format!(
            "HTTP {} / {} ms",
            response.status().as_u16(),
            start.elapsed().as_millis()
        ),
        Err(error) => {
            let kind = if error.is_timeout() {
                "timeout"
            } else if error.is_connect() {
                "connect/TLS error"
            } else {
                "request failed"
            };
            format!("{kind} / {} ms", start.elapsed().as_millis())
        }
    }
}

#[tokio::main(flavor = "current_thread")]
async fn main() {
    if std::env::args().any(|arg| arg == "--local") || std::env::args().len() == 1 {
        if let Err(error) = local::run().await {
            eprintln!("Local proxy: {error}");
            std::process::exit(1);
        }
        return;
    }
    println!("Luminary Zapret - experimental HTTPS diagnostic");
    println!("Certificate verification remains enabled.");
    println!("Results are HTTP response headers, NOT video playback or full site availability.\n");
    let result = if std::env::args().any(|arg| arg == "--adaptive") {
        adaptive::run().await
    } else {
        run().await
    };
    if result.is_err() {
        eprintln!("Could not initialize or stop the diagnostic.");
    }
    if !std::env::args().any(|arg| arg == "--noninteractive") {
        println!("\nFinished. Press Enter to close.");
        let _ = std::io::stdin().read_line(&mut String::new());
    }
    if result.is_err() {
        std::process::exit(1);
    }
}

async fn run() -> Result<(), ()> {
    let direct = client_builder().build().map_err(|_| ())?;
    let tunnel = ProbeTunnel::start().await.map_err(|_| ())?;
    let via = client_builder()
        .proxy(tunnel.proxy().map_err(|_| ())?)
        .build()
        .map_err(|_| ())?;
    for (name, url) in SITES {
        println!("{name}");
        let before = tunnel.counters();
        let (direct, reframed) = tokio::join!(check(&direct, url), check(&via, url));
        println!("  Direct:   {direct}");
        println!("  Via test: {reframed}");
        let after = tunnel.counters();
        println!(
            "  TLS records reframed: {}, sent unchanged: {}",
            after.fragmented - before.fragmented,
            after.unchanged - before.unchanged
        );
    }
    drop(via);
    tunnel.stop().await.map_err(|_| ())
}
