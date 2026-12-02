//! Takes under a condition (P4-07) compared with plain takes in the digest.

mod common;

use vc_log::conditions::{compare, render};

#[test]
fn straw_takes_are_compared_with_plain_ones() {
    let mut takes = Vec::new();
    for i in 0..6 {
        let mut t = common::take(i + 1).summary;
        t.drill_id = "sustain".into();
        let straw = i < 3;
        t.condition = straw.then(|| "straw".into());
        t.summary.cpps_db = Some(if straw { 14.0 } else { 11.0 });
        t.summary.outcome = if straw || i == 5 { "hit" } else { "miss" }.into();
        takes.push(t);
    }
    // One cork take alone is too few to compare.
    let mut cork = common::take(7).summary;
    cork.drill_id = "sustain".into();
    cork.condition = Some("cork".into());
    takes.push(cork);
    let refs: Vec<&vc_log::TakeSummary> = takes.iter().collect();
    let c = compare(&refs);
    assert_eq!(c.len(), 1, "{c:?}");
    assert_eq!((c[0].with_takes, c[0].without_takes), (3, 3));
    let line = render(&c).unwrap();
    assert!(line.contains("- sustain straw (3 vs 3 takes): hit 100% vs 33%"), "{line}");
    assert!(line.contains("CPPS 14.0 dB vs 11.0 dB"), "{line}");
}
