//! Bounded multi-route diagnostic. Never changes the system proxy.

use luminary_zapret::policy::{select, Decision, Observation, Route};
use luminary_zapret::transport::{ProbeTunnel, TlsProfile};
use reqwest::{redirect::Policy, Client, ClientBuilder};
use std::time::{Duration, Instant};

const SITES: &[(&str, &str)] = &[
    ("Example", "https://example.com/"),
    ("YouTube", "https://www.youtube.com/"),
    ("Instagram", "https://www.instagram.com/"),
    ("Discord Gateway API", "https://discord.com/api/v10/gateway"),
];

fn client_builder() -> ClientBuilder {
    Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(10))
        .pool_max_idle_per_host(0)
        .user_agent("Luminary-Zapret-Adaptive/0.1")
}

async fn sample(
    client: &Client,
    url: &str,
    route: Route,
    tunnel: Option<&ProbeTunnel>,
) -> Observation {
    let before = tunnel.map(ProbeTunnel::counters);
    let start = Instant::now();
    let status = client
        .get(url)
        .send()
        .await
        .ok()
        .map(|response| response.status().as_u16());
    let applied = before
        .zip(tunnel.map(ProbeTunnel::counters))
        .is_some_and(|(before, after)| after.fragmented > before.fragmented);
    Observation {
        route,
        status,
        elapsed_ms: start.elapsed().as_millis(),
        applied,
    }
}

pub async fn run() -> Result<(), ()> {
    let direct = client_builder().build().map_err(|_| ())?;
    let early = ProbeTunnel::start_with_profile(TlsProfile::Early)
        .await
        .map_err(|_| ())?;
    let midpoint = ProbeTunnel::start_with_profile(TlsProfile::Midpoint)
        .await
        .map_err(|_| ())?;
    let early_client = client_builder()
        .proxy(early.proxy().map_err(|_| ())?)
        .build()
        .map_err(|_| ())?;
    let midpoint_client = client_builder()
        .proxy(midpoint.proxy().map_err(|_| ())?)
        .build()
        .map_err(|_| ())?;
    println!("Candidate evaluation: two independent HTTPS probes for each route.");
    for (name, url) in SITES {
        println!("\n{name}");
        let mut observations = Vec::new();
        for trial in 1..=2 {
            let (a, b, c) = tokio::join!(
                sample(&direct, url, Route::Direct, None),
                sample(&early_client, url, Route::Early, Some(&early)),
                sample(&midpoint_client, url, Route::Midpoint, Some(&midpoint)),
            );
            for observation in [a, b, c] {
                let status = observation
                    .status
                    .map_or_else(|| "connection error".to_owned(), |v| format!("HTTP {v}"));
                println!(
                    "  #{trial} {}: {status}, {} ms, transform={}",
                    observation.route.label(),
                    observation.elapsed_ms,
                    observation.applied
                );
                observations.push(observation);
            }
        }
        match select(&observations) {
            Decision::KeepDirect => println!("  Decision: retain direct route"),
            Decision::Candidate(route) => println!(
                "  Candidate: {} (not automatically enabled)",
                route.label()
            ),
            Decision::Inconclusive => println!("  Decision: no reliable candidate"),
        }
    }
    drop(early_client);
    drop(midpoint_client);
    let (a, b) = tokio::join!(early.stop(), midpoint.stop());
    a.map_err(|_| ())?;
    b.map_err(|_| ())
}
