use super::commitments::{read_metadata, MetadataKey, MAX_QUERY_RESULT_BYTES};
use crate::store::facade::codemap_handle::IndexError;
use acdd_core::{
    contracts::limits::QueryBudgetClass,
    format::json::estimate_json_bytes,
    response::{QueryOptions, MAX_PAGE_SIZE},
};
use anyhow::{bail, ensure, Result};
use rusqlite::{types::ValueRef, Connection, ToSql};
use serde_json::{json, Map, Value};

/// Validates query options and returns the current index generation string.
pub(crate) fn generation(conn: &Connection, options: &QueryOptions) -> Result<String> {
    ensure!(
        (1..=MAX_PAGE_SIZE).contains(&options.limit),
        "limit must be 1..=100"
    );
    ensure!(
        options
            .offset
            .checked_add(options.limit)
            .is_some_and(|end| i64::try_from(end).is_ok()),
        "offset is too large"
    );
    ensure!(
        options.offset == 0 || options.generation.is_some(),
        "continuation requires generation from the previous page"
    );
    let current = read_metadata(conn, MetadataKey::OutputRoot)?;
    ensure!(
        options.generation.as_ref().is_none_or(|previous| {
            previous == &current || (previous.len() >= 8 && current.starts_with(previous.as_str()))
        }),
        "index generation changed; restart at offset 0 without generation"
    );
    Ok(current)
}

/// Encodes paginated query items and pagination metadata into a JSON Value.
pub(crate) fn value(
    items: Vec<Value>,
    total: usize,
    options: &QueryOptions,
    generation: &str,
) -> Value {
    let next = options.offset.saturating_add(items.len());
    let has_more = next < total;
    json!({
        "total": total, "offset": options.offset, "limit": options.limit,
        "has_more": has_more, "next_offset": if has_more { Some(next) } else { None },
        "items": items, "generation": generation
    })
}

/// Executes a read-only count query.
pub(crate) fn count(conn: &Connection, sql: &str, params: &[&dyn ToSql]) -> Result<usize> {
    let budget = QueryBudget::inherit_or(conn, QueryBudgetClass::Interactive);
    budget.check()?;
    let mut statement = conn.prepare(sql)?;
    ensure!(statement.readonly(), "query must be read-only");
    let total: i64 = statement
        .query_row(params, |r| r.get(0))
        .map_err(|err| budget.classify_err(err.into()))?;
    budget.check()?;
    Ok(usize::try_from(total)?)
}

/// Executes a paginated query with structural row formatting.
pub(crate) fn query(
    conn: &Connection,
    sql: &str,
    params: &[&dyn ToSql],
    options: &QueryOptions,
) -> Result<Value> {
    query_with_mode(conn, sql, params, options, RowMode::Structural)
}

/// Executes a paginated query with opaque row formatting.
pub(crate) fn query_opaque(
    conn: &Connection,
    sql: &str,
    params: &[&dyn ToSql],
    options: &QueryOptions,
) -> Result<Value> {
    query_with_mode(conn, sql, params, options, RowMode::Opaque)
}

const QUERY_RESULT_TOO_LARGE: &str = "query result exceeds the 8 MiB row budget; narrow the selector or path, request detail='compact' with a smaller limit, or select fewer and smaller SQL columns. Continue paged requests with the returned offset and generation";

fn is_sqlite_too_big(err: &anyhow::Error) -> bool {
    err.chain().any(|cause| {
        matches!(
            cause.downcast_ref::<rusqlite::Error>(),
            Some(rusqlite::Error::SqliteFailure(sqlite_err, _))
                if sqlite_err.code == rusqlite::ErrorCode::TooBig
        )
    })
}

fn query_with_mode(
    conn: &Connection,
    sql: &str,
    params: &[&dyn ToSql],
    options: &QueryOptions,
    mode: RowMode,
) -> Result<Value> {
    let generation = generation(conn, options)?;
    let limit = options.limit;
    let offset = options.offset;
    let mut bindings = params.to_vec();
    bindings.extend([&limit as &dyn ToSql, &offset as &dyn ToSql]);
    let bounded = format!(
        "SELECT COUNT(*) OVER() AS __acdd_total, _q.* FROM ({sql}\n) _q LIMIT ?{} OFFSET ?{}",
        params.len() + 1,
        params.len() + 2
    );
    match rows_with_window_total(conn, &bounded, &bindings, options.limit, mode) {
        Ok((items, window_total)) => {
            let total = match window_total {
                Some(total) => total,
                None if items.is_empty() && options.offset > 0 => {
                    count(conn, &format!("SELECT count(*) FROM ({sql}\n)"), params)?
                }
                None => 0,
            };
            Ok(value(items, total, options, &generation))
        }
        Err(err) if is_sqlite_too_big(&err) => {
            // Window materialization packs all columns into one B-tree record and can hit
            // SQLITE_LIMIT_LENGTH before Rust's 8 MiB row check runs; retry without OVER().
            let paged = format!(
                "SELECT * FROM ({sql}\n) LIMIT ?{} OFFSET ?{}",
                params.len() + 1,
                params.len() + 2
            );
            let items =
                rows_with_mode(conn, &paged, &bindings, options.limit, mode).map_err(|fb| {
                    if is_sqlite_too_big(&fb) {
                        IndexError::RowBudgetExceeded(QUERY_RESULT_TOO_LARGE.to_owned()).into()
                    } else {
                        fb
                    }
                })?;
            let total = count(conn, &format!("SELECT count(*) FROM ({sql}\n)"), params)?;
            Ok(value(items, total, options, &generation))
        }
        Err(err) => Err(err),
    }
}

struct WatchdogState {
    next_id: u64,
    entries: std::collections::BTreeMap<(std::time::Instant, u64), rusqlite::InterruptHandle>,
}

struct BudgetWatchdog {
    state: std::sync::Mutex<WatchdogState>,
    cv: std::sync::Condvar,
}

fn budget_watchdog() -> &'static std::sync::Arc<BudgetWatchdog> {
    static WATCHDOG: std::sync::OnceLock<std::sync::Arc<BudgetWatchdog>> =
        std::sync::OnceLock::new();
    WATCHDOG.get_or_init(|| {
        let wd = std::sync::Arc::new(BudgetWatchdog {
            state: std::sync::Mutex::new(WatchdogState {
                next_id: 1,
                entries: std::collections::BTreeMap::new(),
            }),
            cv: std::sync::Condvar::new(),
        });
        let bg = std::sync::Arc::clone(&wd);
        std::thread::Builder::new()
            .name("acdd-query-budget".into())
            .spawn(move || {
                let mut guard = bg.state.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    let now = std::time::Instant::now();
                    let Some((&(deadline, id), _)) = guard.entries.iter().next() else {
                        guard = bg.cv.wait(guard).unwrap_or_else(|e| e.into_inner());
                        continue;
                    };
                    if deadline <= now {
                        if let Some(handle) = guard.entries.remove(&(deadline, id)) {
                            handle.interrupt();
                        }
                    } else {
                        let (next, _) = bg
                            .cv
                            .wait_timeout(guard, deadline.saturating_duration_since(now))
                            .unwrap_or_else(|e| e.into_inner());
                        guard = next;
                    }
                }
            })
            .expect("spawn query budget watchdog");
        wd
    })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ActiveBudget {
    deadline: std::time::Instant,
    duration: std::time::Duration,
    class: Option<QueryBudgetClass>,
}

use std::sync::{Mutex, OnceLock};

#[derive(Default)]
struct BudgetRegistry {
    active: std::collections::HashMap<usize, ActiveBudget>,
}

fn budget_registry() -> &'static Mutex<BudgetRegistry> {
    static REGISTRY: OnceLock<Mutex<BudgetRegistry>> = OnceLock::new();
    REGISTRY.get_or_init(|| Mutex::new(BudgetRegistry::default()))
}

pub(crate) struct QueryBudget<'a> {
    _conn: &'a Connection,
    conn_key: usize,
    active_duration: std::time::Duration,
    active_class: Option<QueryBudgetClass>,
    prev_budget: Option<ActiveBudget>,
    watch_key: Option<(std::time::Instant, u64)>,
    deadline: std::time::Instant,
}

impl<'a> QueryBudget<'a> {
    /// Returns the active budget snapshot for `conn` on this thread, for worker-lane handoff.
    pub(crate) fn active_snapshot(conn: &Connection) -> Option<ActiveBudget> {
        let conn_key = std::ptr::from_ref(conn) as usize;
        budget_registry()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active
            .get(&conn_key)
            .copied()
    }

    /// Attaches an inherited parent-thread budget onto a worker thread's own `conn`.
    pub(crate) fn attach_inherited(conn: &'a Connection, snapshot: ActiveBudget) -> Self {
        Self::acquire_at(conn, snapshot.deadline, snapshot.duration, snapshot.class)
    }

    /// Acquires a budget for `class`, tightening when stricter and never extending an outer bound.
    pub(crate) fn for_class(conn: &'a Connection, class: QueryBudgetClass) -> Self {
        Self::acquire(conn, class.duration(), Some(class))
    }

    /// Inherits an active outer budget on `conn` without shrinking it, or starts `fallback`.
    pub(crate) fn inherit_or(conn: &'a Connection, fallback: QueryBudgetClass) -> Self {
        let conn_key = std::ptr::from_ref(conn) as usize;
        if let Some(outer) = budget_registry()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active
            .get(&conn_key)
            .copied()
        {
            #[cfg(any(test, feature = "test-support"))]
            record_budget_observation(conn, outer.class, outer.duration);
            return Self {
                _conn: conn,
                conn_key,
                deadline: outer.deadline,
                active_duration: outer.duration,
                active_class: outer.class,
                prev_budget: Some(outer),
                watch_key: None,
            };
        }
        Self::for_class(conn, fallback)
    }

    /// Acquires an explicit duration budget, tightening when stricter and never extending an outer bound.
    pub(crate) fn with_duration(conn: &'a Connection, duration: std::time::Duration) -> Self {
        Self::acquire(conn, duration, None)
    }

    fn acquire(
        conn: &'a Connection,
        duration: std::time::Duration,
        class: Option<QueryBudgetClass>,
    ) -> Self {
        let now = std::time::Instant::now();
        let req = now.checked_add(duration).unwrap_or(now);
        Self::acquire_at(conn, req, duration, class)
    }

    fn acquire_at(
        conn: &'a Connection,
        req: std::time::Instant,
        duration: std::time::Duration,
        class: Option<QueryBudgetClass>,
    ) -> Self {
        let conn_key = std::ptr::from_ref(conn) as usize;
        let prev_budget = budget_registry()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active
            .get(&conn_key)
            .copied();
        let (deadline, active_duration, active_class, installs_watch) = match prev_budget {
            Some(outer) if outer.deadline <= req => {
                (outer.deadline, outer.duration, outer.class, false)
            }
            _ => (req, duration, class, true),
        };
        #[cfg(any(test, feature = "test-support"))]
        record_budget_observation(conn, active_class, active_duration);
        budget_registry()
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .active
            .insert(
                conn_key,
                ActiveBudget {
                    deadline,
                    duration: active_duration,
                    class: active_class,
                },
            );
        let watch_key = if installs_watch {
            let wd = budget_watchdog();
            let mut guard = wd.state.lock().unwrap_or_else(|e| e.into_inner());
            let id = guard.next_id;
            guard.next_id = id.wrapping_add(1);
            let earlier = guard
                .entries
                .keys()
                .next()
                .is_none_or(|&(first, _)| deadline < first);
            guard
                .entries
                .insert((deadline, id), conn.get_interrupt_handle());
            if earlier {
                wd.cv.notify_one();
            }
            Some((deadline, id))
        } else {
            None
        };
        Self {
            _conn: conn,
            conn_key,
            deadline,
            active_duration,
            active_class,
            prev_budget,
            watch_key,
        }
    }

    pub(crate) fn check(&self) -> Result<()> {
        IndexError::within_budget_for(
            std::time::Instant::now() < self.deadline,
            self.active_duration,
            self.active_class,
        )
    }

    pub(crate) fn classify_err(&self, err: anyhow::Error) -> anyhow::Error {
        let interrupted = err.chain().any(|cause| {
            matches!(
                cause.downcast_ref::<rusqlite::Error>(),
                Some(rusqlite::Error::SqliteFailure(e, _))
                    if e.code == rusqlite::ErrorCode::OperationInterrupted
            )
        });
        if interrupted && std::time::Instant::now() >= self.deadline {
            let msg = format!(
                "graph query exceeded {} SQLite budget",
                acdd_core::contracts::limits::format_budget_duration(self.active_duration)
            );
            return IndexError::OperationInterrupted(
                crate::store::facade::codemap_handle::QueryInterrupt::with_budget(
                    msg,
                    Some(self.active_duration),
                    self.active_class,
                ),
            )
            .into();
        }
        err
    }
}

impl Drop for QueryBudget<'_> {
    fn drop(&mut self) {
        {
            let mut reg = budget_registry().lock().unwrap_or_else(|e| e.into_inner());
            match self.prev_budget {
                Some(prev) => {
                    reg.active.insert(self.conn_key, prev);
                }
                None => {
                    reg.active.remove(&self.conn_key);
                }
            }
        }
        if let Some(key) = self.watch_key {
            let wd = budget_watchdog();
            wd.state
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .entries
                .remove(&key);
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct QueryBudgetSnapshot {
    pub deadline: std::time::Instant,
    pub duration: std::time::Duration,
    pub class: Option<QueryBudgetClass>,
}

#[cfg(any(test, feature = "test-support"))]
pub fn active_budget_snapshot(conn: &Connection) -> Option<QueryBudgetSnapshot> {
    let conn_key = std::ptr::from_ref(conn) as usize;
    budget_registry()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .active
        .get(&conn_key)
        .map(|b| QueryBudgetSnapshot {
            deadline: b.deadline,
            duration: b.duration,
            class: b.class,
        })
}

#[cfg(any(test, feature = "test-support"))]
pub fn with_query_budget<R>(
    conn: &Connection,
    class: QueryBudgetClass,
    inherit: bool,
    f: impl FnOnce() -> R,
) -> R {
    let _guard = if inherit {
        QueryBudget::inherit_or(conn, class)
    } else {
        QueryBudget::for_class(conn, class)
    };
    f()
}

#[cfg(any(test, feature = "test-support"))]
pub fn with_query_budget_duration<R>(
    conn: &Connection,
    duration: std::time::Duration,
    f: impl FnOnce() -> R,
) -> R {
    let _guard = QueryBudget::with_duration(conn, duration);
    f()
}

#[cfg(any(test, feature = "test-support"))]
type BudgetObs = (Option<QueryBudgetClass>, std::time::Duration);

#[cfg(any(test, feature = "test-support"))]
fn budget_observers() -> &'static std::sync::Mutex<std::collections::HashMap<String, Vec<BudgetObs>>>
{
    static OBS: std::sync::OnceLock<
        std::sync::Mutex<std::collections::HashMap<String, Vec<BudgetObs>>>,
    > = std::sync::OnceLock::new();
    OBS.get_or_init(Default::default)
}

#[cfg(any(test, feature = "test-support"))]
fn record_budget_observation(
    conn: &Connection,
    class: Option<QueryBudgetClass>,
    duration: std::time::Duration,
) {
    let mut map = budget_observers().lock().unwrap_or_else(|e| e.into_inner());
    if let Some(log) = conn.path().and_then(|p| map.get_mut(p)) {
        log.push((class, duration));
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn capture_budget_acquisitions<R>(
    conn: &Connection,
    f: impl FnOnce() -> R,
) -> (R, Vec<BudgetObs>) {
    let key = conn.path().unwrap_or_default().to_owned();
    budget_observers()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .insert(key.clone(), Vec::new());
    let out = f();
    let log = budget_observers()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .remove(&key)
        .unwrap_or_default();
    (out, log)
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum RowMode {
    Structural,
    Opaque,
}

/// Executes bounded read-only SQL and converts rows to JSON values.
pub fn rows(
    conn: &Connection,
    sql: &str,
    params: &[&dyn rusqlite::ToSql],
    limit: usize,
) -> Result<Vec<Value>> {
    rows_with_mode(conn, sql, params, limit, RowMode::Structural)
}

pub(crate) fn rows_with_mode(
    conn: &Connection,
    sql: &str,
    params: &[&dyn rusqlite::ToSql],
    limit: usize,
    mode: RowMode,
) -> Result<Vec<Value>> {
    let (items, _, _) = collect_rows(conn, sql, params, limit, mode, false)?;
    Ok(items)
}

#[cfg(test)]
pub(crate) fn rows_with_mode_and_bytes(
    conn: &Connection,
    sql: &str,
    params: &[&dyn rusqlite::ToSql],
    limit: usize,
    mode: RowMode,
) -> Result<(Vec<Value>, usize)> {
    let (items, _, bytes) = collect_rows(conn, sql, params, limit, mode, false)?;
    Ok((items, bytes))
}

pub(crate) fn rows_with_window_total(
    conn: &Connection,
    sql: &str,
    params: &[&dyn rusqlite::ToSql],
    limit: usize,
    mode: RowMode,
) -> Result<(Vec<Value>, Option<usize>)> {
    let (items, total, _) = collect_rows(conn, sql, params, limit, mode, true)?;
    Ok((items, total))
}

#[inline]
fn i64_decimal_len(number: i64) -> usize {
    number
        .unsigned_abs()
        .checked_ilog10()
        .map_or(1, |l| l as usize + 1)
        + usize::from(number < 0)
}

#[inline]
fn exact_json_str_bytes(text: &str) -> usize {
    if text.bytes().all(|b| b >= 0x20 && b != b'"' && b != b'\\') {
        text.len().saturating_add(2)
    } else {
        estimate_json_bytes(text)
    }
}

fn serialize_query_row(
    row: &rusqlite::Row<'_>,
    names: &[String],
    key_colon_bytes: &[usize],
    start_col: usize,
    mode: RowMode,
    avail: usize,
) -> Result<(Value, usize)> {
    let (mut value, mut row_bytes, mut prop_count) = (Map::new(), 2usize, 0usize);
    for i in start_col..names.len() {
        let name = &names[i];
        if mode == RowMode::Structural
            && matches!(
                name.as_str(),
                "node_hash" | "path_hash" | "path_id" | "owner_path_id"
            )
        {
            continue;
        }
        if names[i + 1..].iter().any(|later| later == name) {
            value.entry(name.clone()).or_insert(Value::Null);
            continue;
        }
        let raw = row.get_ref(i)?;
        let json_col = mode == RowMode::Structural
            && matches!(
                name.as_str(),
                "details" | "invariants" | "referenced_symbols"
            );
        let min_val = match raw {
            ValueRef::Null => 4,
            ValueRef::Integer(n) => i64_decimal_len(n),
            ValueRef::Real(_) => 1,
            ValueRef::Text(_) if json_col => 1,
            ValueRef::Text(b) => b.len().saturating_add(2),
            ValueRef::Blob(b) => b.len().saturating_mul(2).saturating_add(2),
        };
        let overhead = usize::from(prop_count > 0).saturating_add(key_colon_bytes[i]);
        if row_bytes.saturating_add(overhead).saturating_add(min_val) > avail {
            return Err(IndexError::RowBudgetExceeded(QUERY_RESULT_TOO_LARGE.to_owned()).into());
        }
        let (cell, val_bytes) = sqlite_cell_json(raw, json_col);
        row_bytes = row_bytes.saturating_add(overhead).saturating_add(val_bytes);
        prop_count += 1;
        if row_bytes > avail {
            return Err(IndexError::RowBudgetExceeded(QUERY_RESULT_TOO_LARGE.to_owned()).into());
        }
        value.insert(name.clone(), cell);
    }
    Ok((Value::Object(value), row_bytes))
}

fn collect_rows(
    conn: &Connection,
    sql: &str,
    params: &[&dyn rusqlite::ToSql],
    limit: usize,
    mode: RowMode,
    strip_leading_total: bool,
) -> Result<(Vec<Value>, Option<usize>, usize)> {
    if limit == 0 || limit > 500000 {
        bail!("internal row budget exceeded");
    }
    if sql.len() > 64 * 1024 {
        bail!("SQL exceeds64KiB");
    }
    let budget = QueryBudget::inherit_or(conn, QueryBudgetClass::Interactive);
    budget.check()?;
    let mut statement = conn.prepare(sql)?;
    if !statement.readonly() {
        bail!("query must be read-only");
    }
    let names: Vec<_> = statement
        .column_names()
        .into_iter()
        .map(str::to_owned)
        .collect();
    let key_colon_bytes: Vec<usize> = names
        .iter()
        .map(|n| exact_json_str_bytes(n).saturating_add(1))
        .collect();
    let start_col = usize::from(strip_leading_total && !names.is_empty());
    let mut query = statement
        .query(params)
        .map_err(|err| budget.classify_err(err.into()))?;
    let (mut result, mut total_bytes, mut window_total) = (Vec::new(), 2usize, None);

    while let Some(row) = query
        .next()
        .map_err(|err| budget.classify_err(err.into()))?
    {
        if strip_leading_total && window_total.is_none() {
            window_total = Some(usize::try_from(row.get_ref(0)?.as_i64()?)?);
        }
        let row_sep = usize::from(!result.is_empty());
        let avail = MAX_QUERY_RESULT_BYTES
            .saturating_sub(total_bytes)
            .saturating_sub(row_sep);
        let (row_obj, row_bytes) =
            serialize_query_row(row, &names, &key_colon_bytes, start_col, mode, avail)?;
        total_bytes = total_bytes
            .saturating_add(row_sep)
            .saturating_add(row_bytes);
        result.push(row_obj);
        if result.len() >= limit {
            break;
        }
    }
    budget.check()?;
    Ok((result, window_total, total_bytes))
}

fn sqlite_cell_json(raw: ValueRef<'_>, json_col: bool) -> (Value, usize) {
    match raw {
        ValueRef::Null => (Value::Null, 4),
        ValueRef::Integer(v) => (json!(v), i64_decimal_len(v)),
        ValueRef::Real(v) => {
            let c = json!(v);
            let l = estimate_json_bytes(&c);
            (c, l)
        }
        ValueRef::Text(v) => {
            let s = String::from_utf8_lossy(v);
            match json_col
                .then(|| serde_json::from_str::<Value>(&s).ok())
                .flatten()
            {
                Some(p) => {
                    let l = estimate_json_bytes(&p);
                    (p, l)
                }
                None => (json!(s), exact_json_str_bytes(&s)),
            }
        }
        ValueRef::Blob(v) => (
            json!(hex::encode(v)),
            v.len().saturating_mul(2).saturating_add(2),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expired_budget_does_not_bleed_across_connections_on_same_thread() {
        let conn_a = Connection::open_in_memory().unwrap();
        let conn_b = Connection::open_in_memory().unwrap();
        {
            let budget_a = QueryBudget::with_duration(&conn_a, std::time::Duration::ZERO);
            let err = budget_a.classify_err(
                rusqlite::Error::SqliteFailure(
                    rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_INTERRUPT),
                    None,
                )
                .into(),
            );
            let classified = IndexError::from_anyhow(err);
            assert!(matches!(
                classified,
                IndexError::OperationInterrupted(ref intr)
                    if intr.duration == Some(std::time::Duration::ZERO)
            ));
        }
        let unbudgeted = IndexError::from_anyhow(
            rusqlite::Error::SqliteFailure(
                rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_INTERRUPT),
                None,
            )
            .into(),
        );
        match unbudgeted {
            IndexError::OperationInterrupted(intr) => assert_eq!(intr.duration, None),
            other => panic!("expected OperationInterrupted, got {other:?}"),
        }
        conn_b.execute_batch("SELECT 1;").unwrap();
        assert!(
            active_budget_snapshot(&conn_a).is_none() && active_budget_snapshot(&conn_b).is_none()
        );
    }

    #[test]
    fn short_lived_workers_reclaim_budget_registry_on_drop() {
        let handles: Vec<_> = (0..4)
            .map(|_| {
                std::thread::spawn(|| {
                    let conn = Connection::open_in_memory().unwrap();
                    let budget = QueryBudget::with_duration(&conn, std::time::Duration::ZERO);
                    let err = budget.check().unwrap_err();
                    assert!(matches!(
                        IndexError::from_anyhow(err),
                        IndexError::OperationInterrupted(ref intr)
                            if intr.duration == Some(std::time::Duration::ZERO)
                    ));
                    drop(budget);
                    assert!(active_budget_snapshot(&conn).is_none());
                })
            })
            .collect();
        for h in handles {
            h.join().unwrap();
        }
    }

    #[test]
    fn raw_sql_interrupt_under_budget_preserves_duration_and_class() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE local_facts(path,facts_blob);CREATE TABLE files(path,status,file_role);",
        )
        .unwrap();
        let (dur, budget) = (
            std::time::Duration::from_millis(5),
            QueryBudget::with_duration(&conn, std::time::Duration::from_millis(5)),
        );
        let deadline = budget.deadline;
        conn.progress_handler(
            1,
            Some(move || {
                while std::time::Instant::now() < deadline {
                    std::hint::spin_loop();
                }
                true
            }),
        );
        let Err(err) = crate::spectrum::lint::types::load_local_facts_bundle(&conn) else {
            panic!("expected interrupt");
        };
        let IndexError::OperationInterrupted(intr) = IndexError::from_anyhow(err) else {
            panic!("wrong error");
        };
        assert_eq!(
            (intr.duration, intr.class),
            (Some(dur), budget.active_class)
        );
    }
}
