//! Conservative selection for the diagnostic, not a production routing policy.
//!
//! HTTP response headers and a successful transformation do not demonstrate
//! media playback, site rendering, or bypass of a particular DPI system.

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Route {
    Direct,
    Early,
    Midpoint,
}

impl Route {
    pub fn label(self) -> &'static str {
        match self {
            Self::Direct => "direct",
            Self::Early => "TLS early",
            Self::Midpoint => "TLS midpoint",
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Observation {
    pub route: Route,
    pub status: Option<u16>,
    pub elapsed_ms: u128,
    pub applied: bool,
}

impl Observation {
    pub fn is_candidate_success(self) -> bool {
        matches!(self.status, Some(200..=299)) && (self.route == Route::Direct || self.applied)
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Decision {
    KeepDirect,
    Candidate(Route),
    Inconclusive,
}

/// Require two successful measurements for a route. Never alter healthy
/// direct connections solely because one proxy probe was faster.
/// A non-direct route is only a provisional candidate, not an enabled rule.
pub fn select(observations: &[Observation]) -> Decision {
    let reliable = |route| {
        let samples: Vec<_> = observations.iter().filter(|o| o.route == route).collect();
        if samples.len() < 2 || !samples.iter().all(|o| o.is_candidate_success()) {
            return None;
        }
        samples.iter().map(|o| o.elapsed_ms).max()
    };
    if reliable(Route::Direct).is_some() {
        return Decision::KeepDirect;
    }
    // A single transient direct failure is not evidence that a proxy is necessary.
    // Even an HTTP refusal is evidence that transport worked.
    let baseline: Vec<_> = observations
        .iter()
        .filter(|o| o.route == Route::Direct)
        .collect();
    if baseline.len() < 2 || baseline.iter().any(|o| o.status.is_some()) {
        return Decision::Inconclusive;
    }
    [Route::Early, Route::Midpoint]
        .into_iter()
        .filter_map(|route| reliable(route).map(|latency| (route, latency)))
        .min_by_key(|(_, latency)| *latency)
        .map_or(Decision::Inconclusive, |(route, _)| {
            Decision::Candidate(route)
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn observation(
        route: Route,
        status: Option<u16>,
        elapsed_ms: u128,
        applied: bool,
    ) -> Observation {
        Observation {
            route,
            status,
            elapsed_ms,
            applied,
        }
    }

    #[test]
    fn keeps_healthy_direct_connection_even_if_proxy_is_faster() {
        let direct = observation(Route::Direct, Some(200), 400, false);
        let via = observation(Route::Early, Some(200), 100, true);
        assert_eq!(select(&[direct, via, direct, via]), Decision::KeepDirect);
    }

    #[test]
    fn chooses_only_repeatedly_successful_applied_strategy() {
        let direct = observation(Route::Direct, None, 1000, false);
        let a = observation(Route::Early, Some(200), 120, true);
        let b = observation(Route::Midpoint, Some(200), 80, true);
        assert_eq!(
            select(&[direct, direct, a, a, b, b]),
            Decision::Candidate(Route::Midpoint)
        );
    }

    #[test]
    fn intermittent_direct_connection_does_not_propose_proxy() {
        let direct_ok = observation(Route::Direct, Some(200), 210, false);
        let direct_failed = observation(Route::Direct, None, 10000, false);
        let proxy = observation(Route::Early, Some(200), 219, true);
        assert_eq!(
            select(&[direct_failed, direct_ok, proxy, proxy]),
            Decision::Inconclusive
        );
    }

    #[test]
    fn needs_direct_baseline_before_proposing_proxy() {
        let proxy = observation(Route::Early, Some(200), 219, true);
        assert_eq!(select(&[proxy, proxy]), Decision::Inconclusive);
    }

    #[test]
    fn one_success_is_not_enough() {
        let a = observation(Route::Early, Some(200), 120, true);
        assert_eq!(select(&[a]), Decision::Inconclusive);
    }

    #[test]
    fn http_response_is_not_a_transport_failure() {
        let proxy = observation(Route::Early, Some(200), 120, true);
        let timeout = observation(Route::Direct, None, 8000, false);
        for code in [301, 302, 307, 308, 401, 403, 429, 500, 503] {
            let direct = observation(Route::Direct, Some(code), 100, false);
            for other in [direct, timeout] {
                assert_eq!(
                    select(&[direct, other, proxy, proxy]),
                    Decision::Inconclusive
                );
            }
        }
    }

    #[test]
    fn rejects_unconfirmed_candidates_with_complete_baseline() {
        let direct = observation(Route::Direct, None, 8000, false);
        let ok = observation(Route::Early, Some(200), 120, true);
        for (status, applied) in [
            (Some(302), true),
            (Some(403), true),
            (Some(429), true),
            (Some(200), false),
            (None, true),
        ] {
            let bad = observation(Route::Early, status, 100, applied);
            assert_eq!(select(&[direct, direct, ok, bad]), Decision::Inconclusive);
        }
    }
}
