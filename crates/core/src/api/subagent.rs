//! A harness's own subagent inside a turn, which is not a thread of its own.
use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::Item;

/// How a native subagent stands, as its supplier says.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, TS)]
#[ts(export)]
#[serde(rename_all = "camelCase")]
pub enum NativeSubagentStatus {
    Running,
    Completed,
    Failed,
    /// Stopped before it finished.
    Stopped,
}

/// The most items a native subagent's item keeps of what it sent.
pub const NATIVE_SUBAGENT_ITEMS: usize = 100;
/// The most JSON bytes those items take together, beyond the newest one alone.
pub const NATIVE_SUBAGENT_BYTES: usize = 128 * 1024;

/// `item` added to a native subagent's `items`, in place of one with its id:
/// the oldest are let go, and counted in `omitted`, until the rest are within
/// [`NATIVE_SUBAGENT_ITEMS`] and [`NATIVE_SUBAGENT_BYTES`]; the newest is always kept.
pub fn keep_subagent_item(items: &mut Vec<Item>, omitted: &mut u32, item: Item) {
    match items.iter_mut().find(|i| i.id == item.id) {
        Some(shown) => *shown = item,
        None => items.push(item),
    }
    let size = |i: &Item| serde_json::to_string(i).map_or(0, |s| s.len());
    let mut bytes: usize = items.iter().map(size).sum();
    while items.len() > 1 && (items.len() > NATIVE_SUBAGENT_ITEMS || bytes > NATIVE_SUBAGENT_BYTES) {
        bytes -= size(&items.remove(0));
        *omitted += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{ItemBody, ItemId};

    fn said(id: &str, text: &str) -> Item {
        Item { id: ItemId(id.into()), body: ItemBody::AgentMessage { text: text.into(), phase: None }, done: true }
    }

    #[test]
    fn eviction_stops_as_soon_as_the_remaining_items_fit_the_byte_limit() {
        let bytes = |item: &Item| serde_json::to_vec(item).unwrap().len();
        for excess in [0, 1] {
            let (a, b) = (said("a", "first"), said("b", "second"));
            let budget = NATIVE_SUBAGENT_BYTES + excess;
            let padding = budget - bytes(&b) - bytes(&said("c", ""));
            let c = said("c", &"x".repeat(padding));
            assert!(bytes(&a) + bytes(&b) <= NATIVE_SUBAGENT_BYTES);
            assert_eq!(bytes(&b) + bytes(&c), budget);

            let (mut items, mut omitted) = (Vec::new(), 0);
            for item in [a, b, c] {
                keep_subagent_item(&mut items, &mut omitted, item);
            }
            let ids: Vec<_> = items.iter().map(|item| item.id.0.as_str()).collect();
            let expected = if excess == 0 { (vec!["b", "c"], 1) } else { (vec!["c"], 2) };
            assert_eq!((ids, omitted), expected);
        }
    }

    #[test]
    fn a_subagent_keeps_its_newest_items_within_the_bounds_and_counts_the_rest() {
        let (mut items, mut omitted) = (Vec::new(), 0);
        for n in 0..NATIVE_SUBAGENT_ITEMS + 3 {
            keep_subagent_item(&mut items, &mut omitted, said(&n.to_string(), "x"));
        }
        assert_eq!((items.len(), omitted), (NATIVE_SUBAGENT_ITEMS, 3));
        assert_eq!(items[0].id.0, "3", "the oldest went first");
        keep_subagent_item(&mut items, &mut omitted, said("102", "again"));
        assert_eq!((items.len(), omitted), (NATIVE_SUBAGENT_ITEMS, 3), "an item told again replaces itself");

        let big = "y".repeat(NATIVE_SUBAGENT_BYTES / 2);
        keep_subagent_item(&mut items, &mut omitted, said("a", &big));
        keep_subagent_item(&mut items, &mut omitted, said("b", &big));
        assert_eq!(items.iter().map(|i| i.id.0.as_str()).collect::<Vec<_>>(), ["b"], "within the bytes, the newest kept");
        let whole = "z".repeat(NATIVE_SUBAGENT_BYTES * 2);
        keep_subagent_item(&mut items, &mut omitted, said("c", &whole));
        assert_eq!(items.len(), 1, "the newest alone, however large");
        assert_eq!(omitted as usize, 3 + NATIVE_SUBAGENT_ITEMS + 2);
    }
}
