//! Bounded multi-route diagnostic. Never changes the system proxy.

use crate::policy::{select, Decision, Observation, Route};
use crate::transport::{ProbeTunnel, TlsProfile};
use reqwest::{redirect::Policy, Client, ClientBuilder};
use std::time::{Duration, Instant};

pub const SITES: &[(&str, &str)] = &[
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

/// Failure to initialize or shut down the diagnostic tunnels.
#[derive(Debug)]
pub struct ProbeError;

pub async fn run(
    mut report: impl FnMut(&'static str, Vec<Observation>, Decision),
) -> Result<(), ProbeError> {
    let direct = client_builder().build().map_err(|_| ProbeError)?;
    let early = ProbeTunnel::start_with_profile(TlsProfile::Early)
        .await
        .map_err(|_| ProbeError)?;
    let midpoint = ProbeTunnel::start_with_profile(TlsProfile::Midpoint)
        .await
        .map_err(|_| ProbeError)?;
    let early_client = client_builder()
        .proxy(early.proxy().map_err(|_| ProbeError)?)
        .build()
        .map_err(|_| ProbeError)?;
    let midpoint_client = client_builder()
        .proxy(midpoint.proxy().map_err(|_| ProbeError)?)
        .build()
        .map_err(|_| ProbeError)?;
    for (name, url) in SITES {
        let mut observations = Vec::new();
        for _ in 1..=2 {
            let (a, b, c) = tokio::join!(
                sample(&direct, url, Route::Direct, None),
                sample(&early_client, url, Route::Early, Some(&early)),
                sample(&midpoint_client, url, Route::Midpoint, Some(&midpoint)),
            );
            observations.extend([a, b, c]);
        }
        let decision = select(&observations);
        report(name, observations, decision);
    }
    drop(early_client);
    drop(midpoint_client);
    let (a, b) = tokio::join!(early.stop(), midpoint.stop());
    a.map_err(|_| ProbeError)?;
    b.map_err(|_| ProbeError)
}
