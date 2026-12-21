//! Bounded multi-route diagnostic. Never changes the system proxy.

use crate::policy::{select, Decision, Observation, Route};
use crate::transport::{ProbeTunnel, TlsProfile};
use reqwest::{redirect::Policy, Client, ClientBuilder};
use std::error::Error;
use std::io;
use std::time::{Duration, Instant};

pub const SITES: &[(&str, &str)] = &[
    ("Example", "https://example.com/"),
    ("YouTube", "https://www.youtube.com/"),
    ("Instagram", "https://www.instagram.com/"),
    ("Discord Gateway API", "https://discord.com/api/v10/gateway"),
];

/// Sanitized transport errors. Never display raw URLs, proxy credentials or tokens.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Failure {
    Timeout,
    Reset,
    Refused,
    Closed,
    Tls,
    Connect,
    Request,
}

impl Failure {
    pub fn label(self) -> &'static str {
        match self {
            Self::Timeout => "timeout",
            Self::Reset => "connection reset",
            Self::Refused => "connection refused",
            Self::Closed => "connection closed",
            Self::Tls => "TLS error",
            Self::Connect => "connection error",
            Self::Request => "request error",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Sample {
    pub observation: Observation,
    pub failure: Option<Failure>,
}

fn classify_chain(mut error: &(dyn Error + 'static)) -> Option<Failure> {
    loop {
        if error.is::<rustls::Error>() {
            return Some(Failure::Tls);
        }
        if let Some(io) = error.downcast_ref::<io::Error>() {
            let failure = match io.kind() {
                io::ErrorKind::TimedOut => Some(Failure::Timeout),
                io::ErrorKind::ConnectionReset | io::ErrorKind::ConnectionAborted => {
                    Some(Failure::Reset)
                }
                io::ErrorKind::ConnectionRefused => Some(Failure::Refused),
                io::ErrorKind::UnexpectedEof | io::ErrorKind::BrokenPipe => Some(Failure::Closed),
                _ => None,
            };
            if failure.is_some() {
                return failure;
            }
        }
        error = error.source()?;
    }
}

fn classify(error: &reqwest::Error) -> Failure {
    if error.is_timeout() {
        Failure::Timeout
    } else if let Some(failure) = classify_chain(error) {
        failure
    } else if error.is_connect() {
        Failure::Connect
    } else {
        Failure::Request
    }
}

fn client_builder() -> ClientBuilder {
    Client::builder()
        .no_proxy()
        .redirect(Policy::none())
        .connect_timeout(Duration::from_secs(8))
        .timeout(Duration::from_secs(10))
        .pool_max_idle_per_host(0)
        .user_agent("Luminary-Zapret-Adaptive/0.1")
}

async fn sample(client: &Client, url: &str, route: Route, tunnel: Option<&ProbeTunnel>) -> Sample {
    let before = tunnel.map(ProbeTunnel::counters);
    let start = Instant::now();
    let (status, failure) = match client.get(url).send().await {
        Ok(response) => (Some(response.status().as_u16()), None),
        Err(error) => (None, Some(classify(&error))),
    };
    let applied = before
        .zip(tunnel.map(ProbeTunnel::counters))
        .is_some_and(|(before, after)| after.fragmented > before.fragmented);
    Sample {
        observation: Observation {
            route,
            status,
            elapsed_ms: start.elapsed().as_millis(),
            applied,
        },
        failure,
    }
}

fn evaluate(samples: &[Sample]) -> Decision {
    // Only explicit transport failures qualify for the comparison.
    // Unknown errors and TLS failures require investigation.
    if samples.iter().any(|s| {
        s.observation.route == Route::Direct
            && s.observation.status.is_none()
            && !matches!(
                s.failure,
                Some(Failure::Timeout | Failure::Reset | Failure::Refused | Failure::Closed)
            )
    }) {
        return Decision::Inconclusive;
    }
    let measurements: Vec<_> = samples.iter().map(|s| s.observation).collect();
    select(&measurements)
}

/// Failure to initialize or shut down the diagnostic tunnels.
#[derive(Debug)]
pub struct ProbeError;

pub async fn run(
    mut report: impl FnMut(&'static str, Vec<Sample>, Decision),
) -> Result<(), ProbeError> {
    let (left, right) = SITES.split_at(SITES.len() / 2);
    let mut reports = Vec::new();
    let (a, b) = tokio::join!(batch(left), batch(right));
    for results in [a, b] {
        reports.extend(results?);
    }
    for (name, samples) in reports {
        let decision = evaluate(&samples);
        report(name, samples, decision);
    }
    Ok(())
}

async fn batch(
    sites: &[(&'static str, &'static str)],
) -> Result<Vec<(&'static str, Vec<Sample>)>, ProbeError> {
    let mut reports = Vec::new();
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
    for (name, url) in sites {
        let mut observations = Vec::new();
        for _ in 1..=2 {
            let (a, b, c) = tokio::join!(
                sample(&direct, url, Route::Direct, None),
                sample(&early_client, url, Route::Early, Some(&early)),
                sample(&midpoint_client, url, Route::Midpoint, Some(&midpoint)),
            );
            observations.extend([a, b, c]);
        }
        reports.push((*name, observations));
    }
    drop(early_client);
    drop(midpoint_client);
    let (a, b) = tokio::join!(early.stop(), midpoint.stop());
    a.map_err(|_| ProbeError)?;
    b.map_err(|_| ProbeError)?;
    Ok(reports)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn direct_tls_or_ambiguous_error_blocks_recommendation() {
        let mut direct = Sample {
            observation: Observation {
                route: Route::Direct,
                status: None,
                elapsed_ms: 8000,
                applied: false,
            },
            failure: Some(Failure::Timeout),
        };
        let proxy = Sample {
            observation: Observation {
                route: Route::Early,
                status: Some(200),
                elapsed_ms: 200,
                applied: true,
            },
            failure: None,
        };
        let timeout = direct;
        assert_eq!(
            evaluate(&[direct, timeout, proxy, proxy]),
            Decision::Candidate(Route::Early)
        );
        for failure in [Failure::Tls, Failure::Request, Failure::Connect] {
            direct.failure = Some(failure);
            assert_eq!(
                evaluate(&[direct, timeout, proxy, proxy]),
                Decision::Inconclusive
            );
        }
    }

    #[test]
    fn distinguishes_reset_from_timeout_and_tls() {
        let reset = io::Error::new(io::ErrorKind::ConnectionReset, "test");
        assert_eq!(classify_chain(&reset), Some(Failure::Reset));
        let timeout = io::Error::new(io::ErrorKind::TimedOut, "test");
        assert_eq!(classify_chain(&timeout), Some(Failure::Timeout));
        let tls = rustls::Error::General("test".into());
        assert_eq!(classify_chain(&tls), Some(Failure::Tls));
    }

    #[test]
    fn does_not_guess_unknown_errors() {
        let other = io::Error::other("connection reset");
        assert_eq!(classify_chain(&other), None);
    }
}
