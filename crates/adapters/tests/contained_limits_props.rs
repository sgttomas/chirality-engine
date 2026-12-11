//! Properties of a contained session's limits (`IF-14`), over generated
//! values: `new` takes exactly the limits within their ranges, and the bound
//! a host reserves (`max_bytes`) never shrinks as a limit grows and always
//! covers unread events' strings.

mod contained_support;

use chirality_engine_adapters::codex::contained::ContainedCodex;
use chirality_engine_adapters::contained::{ContainedError, ContainedLimits};
use contained_support::{catalog, config, frames};
use proptest::prelude::*;

/// Each limit's range; `calls_per_turn` starts at `pending_calls`.
const BOUNDS: [(u32, u32); 8] = [(1, 16), (16, 1024), (1, 65_536), (1, 65_536), (1024, 65_536), (256 * 1024, 16 * 1024 * 1024), (1024, 128 * 1024), (1, 32)];

fn limits([pending_calls, calls_per_turn, calls, argument_bytes, response_bytes, event_bytes, catalog_bytes, connections]: [u32; 8]) -> ContainedLimits {
    ContainedLimits { pending_calls, calls_per_turn, calls, argument_bytes, response_bytes, event_bytes, catalog_bytes, connections }
}

fn within(values: &[u32; 8]) -> bool {
    let calls_per_turn = (values[0]..=1024).contains(&values[1]);
    values.iter().zip(BOUNDS).enumerate().all(|(at, (v, (low, high)))| if at == 1 { calls_per_turn } else { (low..=high).contains(v) })
}

/// A value at, just inside or just outside one limit's range, or anywhere between.
fn near((low, high): (u32, u32)) -> impl Strategy<Value = u32> {
    prop_oneof![Just(0), Just(low - 1), Just(low), Just(high), Just(high + 1), low..=high, 0..=high.saturating_mul(2)]
}

fn in_bounds() -> impl Strategy<Value = [u32; 8]> {
    BOUNDS.map(|(low, high)| low..=high)
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 64, failure_persistence: None, ..ProptestConfig::default() })]

    #[test]
    fn new_takes_exactly_the_limits_within_their_ranges(values in prop_oneof![in_bounds(), BOUNDS.map(near)]) {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        let _entered = runtime.enter();
        let (transport, _host) = frames();
        match ContainedCodex::new(config(transport, catalog()).with(limits(values))) {
            Ok(_) => prop_assert!(within(&values), "took {values:?}"),
            Err(error) => {
                prop_assert!(!within(&values), "refused {values:?}: {error:?}");
                prop_assert_eq!(error, ContainedError::Invalid { reason: "a limit is out of range" });
            }
        }
    }

    #[test]
    fn the_bound_grows_with_each_limit_and_covers_events(values in in_bounds(), which in 0usize..8, more in 1u32..=1024) {
        let base = limits(values);
        let max = ContainedCodex::max_bytes(&base);
        prop_assert_eq!(max, base.max_bytes());
        prop_assert!(max >= u64::from(base.event_bytes), "{max} under the events' {}", base.event_bytes);
        let mut grown = values;
        grown[which] = (values[which].saturating_add(more)).min(BOUNDS[which].1);
        prop_assert!(limits(grown).max_bytes() >= max, "{grown:?} reserves less than {values:?}");
    }
}

trait With {
    fn with(self, limits: ContainedLimits) -> Self;
}

impl With for chirality_engine_adapters::codex::contained::ContainedConfig {
    fn with(mut self, limits: ContainedLimits) -> Self {
        self.limits = limits;
        self
    }
}
