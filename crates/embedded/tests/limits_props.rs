//! Properties of the embedded engine's limits (`IF-02`), over generated
//! values: `new` takes exactly the limits within the design's bounds, and the
//! memory a host reserves (`max_bytes`) never shrinks as a limit grows and
//! always covers unread events' strings.

use chirality_engine_embedded::*;
use proptest::prelude::*;
use tokio::sync::mpsc;

const TOOLS: &str = r#"[{"type":"function","name":"solve","description":"Solve.","inputSchema":{"type":"object"}}]"#;

/// Each limit's design bounds (`docs/embedding.md`).
const BOUNDS: [(u32, u32); 5] = [(1, 16), (1, 1024), (1, 65_536), (1, 65_536), (256 * 1024, 16 * 1024 * 1024)];

fn limits([pending_calls, calls_per_turn, argument_bytes, result_bytes, event_bytes]: [u32; 5]) -> EmbeddedLimits {
    EmbeddedLimits { pending_calls, calls_per_turn, argument_bytes, result_bytes, event_bytes }
}

fn config(limits: EmbeddedLimits) -> EmbeddedConfig {
    let (_, from_codex) = mpsc::channel(1);
    let (to_codex, _) = mpsc::channel(1);
    EmbeddedConfig {
        transport: HostTransport { from_codex, to_codex },
        work_dir: "/scratch/work".into(),
        namespace: "estimate".into(),
        namespace_description: "Estimate tools.".into(),
        tools: TOOLS.into(),
        limits,
        policy: EmbeddedPolicy::Permissive,
    }
}

/// A value at, just inside or just outside one limit's bounds, or anywhere between.
fn near((low, high): (u32, u32)) -> impl Strategy<Value = u32> {
    prop_oneof![Just(0), Just(low - 1), Just(low), Just(high), Just(high + 1), low..=high, 0..=high.saturating_mul(2)]
}

fn in_bounds() -> impl Strategy<Value = [u32; 5]> {
    BOUNDS.map(|(low, high)| low..=high)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn new_takes_exactly_the_limits_within_bounds(values in prop_oneof![in_bounds(), BOUNDS.map(near)]) {
        let within = values.iter().zip(BOUNDS).all(|(v, (low, high))| (low..=high).contains(v));
        match EmbeddedEngine::new(config(limits(values))) {
            Ok(_) => prop_assert!(within, "took {values:?}"),
            Err(error) => {
                prop_assert!(!within, "refused {values:?}: {error:?}");
                prop_assert_eq!(error, EmbeddedError::Invalid { reason: "a limit is out of range" });
            }
        }
    }

    #[test]
    fn the_reserve_grows_with_each_limit_and_covers_events(values in in_bounds(), which in 0usize..5, more in 1u32..=1024) {
        let base = limits(values);
        let max = EmbeddedEngine::max_bytes(&base);
        prop_assert_eq!(max, embedded_max_bytes(&base));
        prop_assert!(max >= u64::from(base.event_bytes), "{max} under the events' {}", base.event_bytes);
        let mut grown = values;
        grown[which] = (values[which].saturating_add(more)).min(BOUNDS[which].1);
        prop_assert!(EmbeddedEngine::max_bytes(&limits(grown)) >= max, "{grown:?} reserves less than {values:?}");
    }
}
