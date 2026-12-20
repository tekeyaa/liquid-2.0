//! CLI frontend for the shared bounded diagnostic.
use luminary_zapret::policy::Decision;

pub async fn run() -> Result<(), ()> {
    println!("Candidate evaluation: two independent HTTPS probes for each route.");
    luminary_zapret::adaptive::run(|name, observations, decision| {
        println!("\n{name}");
        for (index, observation) in observations.iter().enumerate() {
            let trial = index / 3 + 1;
            let status = observation
                .status
                .map_or_else(|| "connection error".to_owned(), |v| format!("HTTP {v}"));
            println!(
                "  #{trial} {}: {status}, {} ms, transform={}",
                observation.route.label(),
                observation.elapsed_ms,
                observation.applied
            );
        }
        match decision {
            Decision::KeepDirect => println!("  Decision: retain direct route"),
            Decision::Candidate(route) => {
                println!("  Candidate: {} (not automatically enabled)", route.label())
            }
            Decision::Inconclusive => println!("  Decision: no reliable candidate"),
        }
    })
    .await
    .map_err(|_| ())
}
