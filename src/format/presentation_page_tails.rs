use super::core::shorten_hash;
use super::presentation::is_hex_hash;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::BTreeMap;

#[derive(Deserialize, Serialize)]
struct TaskContinuationHintDto {
    #[serde(default)]
    offset: u64,
    #[serde(default)]
    generation: String,
    #[serde(flatten)]
    rest: BTreeMap<String, Value>,
}

#[derive(Deserialize, Serialize)]
struct TaskPaginationDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    total: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    offset: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    generation: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    returned: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    byte_omitted: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    has_more: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next_offset: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    filters: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    continuation_hint: Option<Value>,
    #[serde(flatten)]
    rest: BTreeMap<String, Value>,
}

#[derive(Deserialize, Serialize)]
struct TasksPageDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pagination: Option<TaskPaginationDto>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tasks: Option<Vec<Value>>,
    #[serde(flatten)]
    rest: BTreeMap<String, Value>,
}

#[derive(Deserialize, Serialize)]
struct ItemsPageDto {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    total: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    offset: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    generation: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    has_more: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    next_offset: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    items: Option<Vec<Value>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    returned: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    byte_omitted: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    byte_limited: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    filters: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    request_scope: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    continuation_hint: Option<Value>,
    #[serde(flatten)]
    rest: BTreeMap<String, Value>,
}

fn update_trimmed_page_tail_fields<T>(
    items_slot: &mut Option<Vec<T>>,
    [returned_slot, byte_omitted_slot, has_more_slot, next_offset_slot]: [&mut Option<Value>; 4],
    offset: u64,
    total: Option<u64>,
    fallback_has_more: bool,
) -> Option<(u64, bool)> {
    let items = items_slot.as_mut()?;
    if items.len() <= 1 {
        return None;
    }
    items.pop();
    let returned = items.len() as u64;
    let next = offset.saturating_add(returned);
    let has_more = total.map_or(fallback_has_more, |total| next < total);
    let omitted = byte_omitted_slot
        .as_ref()
        .and_then(Value::as_u64)
        .unwrap_or(0);
    *returned_slot = Some(json!(returned));
    *byte_omitted_slot = Some(json!(omitted.saturating_add(1)));
    *has_more_slot = Some(json!(has_more));
    *next_offset_slot = has_more.then(|| json!(next));
    Some((next, has_more))
}

fn trim_tasks_page_tail(value: &mut Value) -> bool {
    if !value.is_object() {
        return false;
    }
    let Ok(mut page_dto) = serde_json::from_value::<TasksPageDto>(value.clone()) else {
        return false;
    };
    let Some(pagination) = page_dto.pagination.as_mut() else {
        return false;
    };
    let page_is_continuable = pagination.total.as_ref().and_then(Value::as_u64).is_some()
        && pagination.offset.as_ref().and_then(Value::as_u64).is_some()
        && pagination
            .generation
            .as_ref()
            .and_then(Value::as_str)
            .is_some_and(|generation| !generation.is_empty());
    if !page_is_continuable {
        return false;
    }
    let offset = pagination
        .offset
        .as_ref()
        .and_then(Value::as_u64)
        .unwrap_or(0);
    let total = pagination.total.as_ref().and_then(Value::as_u64);
    let Some((next, has_more)) = update_trimmed_page_tail_fields(
        &mut page_dto.tasks,
        [
            &mut pagination.returned,
            &mut pagination.byte_omitted,
            &mut pagination.has_more,
            &mut pagination.next_offset,
        ],
        offset,
        total,
        false,
    ) else {
        return false;
    };
    let filters = pagination.filters.clone().unwrap_or(Value::Null);
    let generation = pagination
        .generation
        .as_ref()
        .and_then(Value::as_str)
        .unwrap_or_default()
        .to_owned();
    if has_more {
        if let Some(hint_val) = pagination
            .continuation_hint
            .as_ref()
            .filter(|hint| hint.is_object())
        {
            if let Ok(mut hint) =
                serde_json::from_value::<TaskContinuationHintDto>(hint_val.clone())
            {
                hint.offset = next;
                hint.generation = generation;
                pagination.continuation_hint = serde_json::to_value(hint).ok();
            }
        } else {
            pagination.continuation_hint = Some(json!(format!(
                "Repeat the same tool with the same filters ({filters}) and generation={generation}, offset={next}."
            )));
        }
    } else {
        pagination.continuation_hint = Some(json!(format!(
            "No next page. Repeat the same tool with the same filters ({filters}) at offset=0 to refresh; generation={generation}."
        )));
    }
    if let Ok(encoded) = serde_json::to_value(page_dto) {
        *value = encoded;
    }
    true
}

fn trim_items_page_tail(value: &mut Value) -> bool {
    if !value.is_object() {
        return false;
    }
    let Ok(mut page) = serde_json::from_value::<ItemsPageDto>(value.clone()) else {
        return false;
    };
    let total = page.total.as_ref().and_then(Value::as_u64);
    let offset = page.offset.as_ref().and_then(Value::as_u64);
    let generation = page
        .generation
        .as_ref()
        .and_then(Value::as_str)
        .filter(|generation| !generation.is_empty())
        .map(str::to_owned);
    let has_more = page.has_more.as_ref().and_then(Value::as_bool) == Some(true);
    let has_usable_cursor = page.next_offset.as_ref().and_then(Value::as_u64).is_some();
    if offset.is_none()
        || generation.is_none()
        || (total.is_none() && !(has_more && has_usable_cursor))
    {
        return false;
    }
    let items_tail_offset = offset.unwrap_or_default();
    let mut items = page.items.take();
    let Some((next, has_more)) = update_trimmed_page_tail_fields(
        &mut items,
        [
            &mut page.returned,
            &mut page.byte_omitted,
            &mut page.has_more,
            &mut page.next_offset,
        ],
        items_tail_offset,
        total,
        has_more,
    ) else {
        return false;
    };
    page.items = items;
    if has_more {
        page.byte_limited = Some(json!(true));
        let generation = generation.as_deref().unwrap_or_default();
        let generation = if is_hex_hash(generation) {
            shorten_hash(generation)
        } else {
            generation
        };
        let filters = page
            .filters
            .as_ref()
            .or(page.request_scope.as_ref())
            .or_else(|| {
                page.continuation_hint
                    .as_ref()
                    .filter(|hint| hint.is_object())
            })
            .map(|v| v.as_str().map_or_else(|| v.to_string(), str::to_owned))
            .unwrap_or_else(|| "the original request filters".to_owned());
        page.continuation_hint = Some(json!(format!("Repeat the same tool and filters ({filters}) with generation={generation} and offset={next}; whole items after this offset were omitted to respect max_output_bytes.")));
    } else {
        page.continuation_hint = None;
    }
    if let Ok(encoded) = serde_json::to_value(page) {
        *value = encoded;
    }
    true
}

pub(super) fn trim_page_tails(value: &mut Value, allow_tasks: bool, allow_items: bool) -> bool {
    if !value.is_object() {
        return false;
    }
    if allow_tasks && trim_tasks_page_tail(value) {
        return true;
    }
    if allow_tasks && value.get("tasks").is_some() {
        return false;
    }
    if allow_items && trim_items_page_tail(value) {
        return true;
    }
    if allow_items && value.get("items").is_some() {
        return false;
    }
    let Ok(mut children) = serde_json::from_value::<BTreeMap<String, Value>>(value.clone()) else {
        return false;
    };
    for child in children.values_mut() {
        if trim_page_tails(child, allow_tasks, allow_items) {
            if let Ok(encoded) = serde_json::to_value(children) {
                *value = encoded;
            }
            return true;
        }
    }
    false
}
