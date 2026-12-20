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
        matches!(self.status, Some(200..=399)) && (self.route == Route::Direct || self.applied)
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
    // Require all direct samples to fail before proposing an alternative.
    let baseline: Vec<_> = observations
        .iter()
        .filter(|o| o.route == Route::Direct)
        .collect();
    if baseline.len() < 2 || baseline.iter().any(|o| o.is_candidate_success()) {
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
    fn ignores_403_429_and_unapplied_transform() {
        let blocked = observation(Route::Early, Some(403), 5, true);
        let rate_limited = observation(Route::Early, Some(429), 5, true);
        let skipped = observation(Route::Midpoint, Some(200), 10, false);
        assert_eq!(
            select(&[blocked, rate_limited, skipped, skipped]),
            Decision::Inconclusive
        );
    }

    #[test]
    fn rejects_inconsistent_candidate() {
        let ok = observation(Route::Early, Some(200), 120, true);
        let fail = observation(Route::Early, None, 1000, false);
        assert_eq!(select(&[ok, fail]), Decision::Inconclusive);
    }
}
