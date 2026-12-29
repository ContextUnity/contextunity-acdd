//! Uniform scored candidate packing wrapping [`acdd_core::pack_knapsack_indices`].

use acdd_core::format::json::estimate_json_bytes;
use acdd_core::{pack_knapsack_indices, KnapsackItem};
use serde_json::{json, Map, Value};

/// Domain-agnostic scored context candidate packed by [`pack_candidates`].
struct ContextCandidate {
    /// Relevance score (`0` candidates are excluded).
    score: u64,
    /// Serialized JSON payload.
    value: Value,
    /// Serialized byte cost including array separator overhead.
    weight: usize,
}

impl ContextCandidate {
    /// Construct a scored candidate, measuring its JSON byte weight plus separator.
    fn new(score: u64, value: Value) -> Self {
        let weight = estimate_json_bytes(&value).saturating_add(1);
        Self {
            score,
            value,
            weight,
        }
    }

    /// Serialized byte weight including separator.
    fn weight(&self) -> usize {
        self.weight
    }
}

/// Pack scored candidates within `capacity`, preserving input order and delegating
/// optimization directly to [`acdd_core::pack_knapsack_indices`].
fn pack_candidates(candidates: Vec<ContextCandidate>, capacity: usize) -> Vec<Value> {
    let knapsack: Vec<KnapsackItem> = candidates
        .iter()
        .map(|c| KnapsackItem {
            weight: c.weight,
            score: c.score,
        })
        .collect();
    let mut selected = pack_knapsack_indices(&knapsack, capacity)
        .into_iter()
        .peekable();
    candidates
        .into_iter()
        .enumerate()
        .filter_map(|(index, candidate)| {
            (selected.peek() == Some(&index)).then(|| {
                selected.next();
                candidate.value
            })
        })
        .collect()
}

/// Packs scored items into a JSON lens, preserving any prior truncation and
/// counting the compact envelope and array separators against the byte limit.
pub fn pack_json_lens<K: Into<String>>(
    envelope: impl IntoIterator<Item = (K, Value)>,
    items: impl ExactSizeIterator<Item = (u64, Value)>,
    max_bytes: usize,
) -> (Value, usize) {
    let mut envelope: Map<String, Value> =
        envelope.into_iter().map(|(k, v)| (k.into(), v)).collect();
    let total = items.len();
    let already_truncated = envelope.get("truncated").and_then(Value::as_bool) == Some(true);
    envelope.entry("total").or_insert_with(|| json!(total));
    envelope.insert("truncated".into(), json!(already_truncated));
    envelope.insert("items".into(), Value::Array(Vec::new()));
    let candidates: Vec<ContextCandidate> = items
        .map(|(score, item)| ContextCandidate::new(score, item))
        .collect();
    let sum = candidates.iter().fold(0_usize, |acc, candidate| {
        acc.saturating_add(candidate.weight())
    });
    let complete_bytes = estimate_json_bytes(&envelope).saturating_add(sum.saturating_sub(1));
    let kept = if total == 0
        || (complete_bytes <= max_bytes && candidates.iter().all(|item| item.score > 0))
    {
        candidates.into_iter().map(|c| c.value).collect()
    } else {
        envelope.insert("truncated".into(), json!(true));
        let mut capacity = max_bytes
            .checked_sub(estimate_json_bytes(&envelope))
            .map_or(0, |remaining| remaining.saturating_add(1));
        // A complete lens must fit with its longer `false` flag.
        if !already_truncated {
            capacity = capacity.min(sum.saturating_sub(1));
        }
        pack_candidates(candidates, capacity)
    };
    envelope.insert("items".into(), Value::Array(kept));
    let packed = Value::Object(envelope);
    let packed_bytes = estimate_json_bytes(&packed);
    (packed, packed_bytes)
}

pub(super) fn is_empty_items_lens(val: &Value) -> bool {
    val.as_object().is_some_and(|obj| {
        obj.get("items")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
            && obj.get("total").and_then(Value::as_u64).unwrap_or(0) == 0
            && obj.get("truncated").and_then(Value::as_bool) != Some(true)
    })
}

pub(super) fn is_exhausted_items_lens(val: &Value) -> bool {
    val.as_object().is_some_and(|obj| {
        obj.get("items")
            .and_then(Value::as_array)
            .is_some_and(Vec::is_empty)
            && (obj.get("truncated").and_then(Value::as_bool) == Some(true)
                || obj.get("total").and_then(Value::as_u64).unwrap_or(0) > 0)
    })
}

pub(super) fn pack_oversized_items_lens(val: Value, max_bytes: usize) -> Option<(Value, usize)> {
    let Value::Object(mut obj) = val else {
        return None;
    };
    let Value::Array(items) = obj.remove("items")? else {
        return None;
    };
    let total = items.len();
    let scored = items
        .into_iter()
        .enumerate()
        .map(|(idx, item)| (u64::try_from(total - idx).unwrap_or(u64::MAX), item));
    let (packed, bytes) = pack_json_lens(obj, scored, max_bytes);
    (bytes <= max_bytes
        && packed["items"]
            .as_array()
            .is_some_and(|items| !items.is_empty()))
    .then_some((packed, bytes))
}
