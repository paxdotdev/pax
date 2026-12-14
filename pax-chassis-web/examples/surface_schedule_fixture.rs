//! Test transport for executing the real Web DTO/shared Rust policy from Node.
#[path = "../src/surface_scheduling.rs"]
mod surface_scheduling;

use std::io::Read;

fn main() {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    let snapshots: Vec<serde_json::Value> = serde_json::from_str(&input).unwrap();
    let mut activity = Default::default();
    let mut latency = Default::default();
    let mut prepared = None;
    let decisions: Vec<_> = snapshots
        .into_iter()
        .map(|snapshot| {
            if snapshot.get("viewport").is_some() {
                let retain_overlap = snapshot
                    .get("retainOverlap")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let mounted = snapshot
                    .get("mounted")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                // DOM tests send the browser's packed rows through the same
                // decoder. Policy-only tests supply the decoded snapshot.
                let observation = if let Some(rows) = snapshot.get("rows") {
                    let rows: Vec<f64> = serde_json::from_value(rows.clone()).unwrap();
                    let input: surface_scheduling::PreparationSnapshot<String> =
                        serde_json::from_value(snapshot).unwrap();
                    input.with_rows(&rows).unwrap()
                } else {
                    serde_json::from_value(snapshot).unwrap()
                };
                let mut next = surface_scheduling::prepare(
                    observation,
                    &mut activity,
                    &mut latency,
                    prepared.as_ref(),
                    retain_overlap,
                )
                .unwrap();
                if mounted {
                    next.extend_nested_reserve(&activity);
                }
                let value = serde_json::to_value(next.summaries()).unwrap();
                prepared = Some(next);
                value
            } else {
                let reserve_incoming = snapshot
                    .get("reserveIncoming")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                let limit_speculation = snapshot
                    .get("limitSpeculation")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false);
                serde_json::to_value(
                    surface_scheduling::schedule(
                        serde_json::from_value(snapshot).unwrap(),
                        &mut activity,
                        prepared.as_ref(),
                        limit_speculation,
                        reserve_incoming,
                    )
                    .unwrap(),
                )
                .unwrap()
            }
        })
        .collect();
    println!("{}", serde_json::to_string(&decisions).unwrap());
}
