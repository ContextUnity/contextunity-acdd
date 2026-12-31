use super::commitments::{read_metadata, MetadataKey, MAX_QUERY_RESULT_BYTES};
use crate::store::facade::codemap_handle::IndexError;
use acdd_core::{
    contracts::limits::QueryBudgetClass,
    format::json::estimate_json_bytes,
    ports::code_client::{common::CodePageView, read_search::DocPageView},
    response::{QueryOptions, MAX_PAGE_SIZE},
};
use anyhow::{bail, ensure, Result};
use rusqlite::{types::ValueRef, Connection, ToSql};
use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Condvar, Mutex, MutexGuard, OnceLock};
use std::time::{Duration, Instant};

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

fn page_bounds(len: usize, total: usize, options: &QueryOptions) -> (bool, Option<usize>) {
    let next = options.offset.saturating_add(len);
    let has_more = next < total;
    (has_more, has_more.then_some(next))
}

/// Encodes paginated query items and pagination metadata into a JSON Value.
pub(crate) fn value(
    items: Vec<Value>,
    total: usize,
    options: &QueryOptions,
    generation: &str,
) -> Value {
    let (has_more, next_offset) = page_bounds(items.len(), total, options);
    json!({
        "total": total, "offset": options.offset, "limit": options.limit,
        "has_more": has_more, "next_offset": next_offset,
        "items": items, "generation": generation
    })
}

/// Builds a canonical typed [`CodePageView`] with pagination metadata.
pub(crate) fn page_view<T>(
    items: Vec<T>,
    total: usize,
    options: &QueryOptions,
    generation: &str,
) -> CodePageView<T> {
    let (has_more, next_offset) = page_bounds(items.len(), total, options);
    CodePageView {
        total: total as u64,
        offset: options.offset as u64,
        limit: options.limit as u64,
        has_more,
        next_offset: next_offset.map(|n| n as u64),
        items,
        generation: generation.to_owned(),
    }
}

/// Builds a canonical typed [`DocPageView`] with pagination metadata.
pub(crate) fn doc_page_view<T>(
    items: Vec<T>,
    total: usize,
    options: &QueryOptions,
    generation: &str,
) -> DocPageView<T> {
    let (has_more, next_offset) = page_bounds(items.len(), total, options);
    DocPageView {
        total: total as u64,
        offset: options.offset,
        limit: options.limit,
        has_more,
        next_offset,
        generation: Some(generation.to_owned()),
        items,
    }
}

/// Executes bounded read-only SQL and maps each row into `T` under `QueryBudget` and the 8 MiB byte cap.
pub fn query_typed_rows<T>(
    conn: &Connection,
    sql: &str,
    params: &[&dyn ToSql],
    limit: usize,
    mut map_row: impl FnMut(&rusqlite::Row<'_>) -> rusqlite::Result<T>,
) -> Result<Vec<T>> {
    Ok(collect_typed_rows(conn, sql, params, limit, false, &mut |r, _| map_row(r))?.0)
}

/// Executes a paginated read-only SQL query and maps rows directly into a typed [`CodePageView<T>`].
pub(crate) fn query_typed_page<T>(
    conn: &Connection,
    sql: &str,
    params: &[&dyn ToSql],
    options: &QueryOptions,
    mut map_row: impl FnMut(&rusqlite::Row<'_>, usize) -> rusqlite::Result<T>,
) -> Result<CodePageView<T>> {
    let (items, total, gen_tok) = query_paged_raw(conn, sql, params, options, |q, b, s| {
        collect_typed_rows(conn, q, b, options.limit, s, &mut map_row)
    })?;
    Ok(page_view(items, total, options, &gen_tok))
}

/// Executes a paginated read-only SQL query and maps rows directly into a typed [`DocPageView<T>`].
pub(crate) fn query_typed_doc_page<T>(
    conn: &Connection,
    sql: &str,
    params: &[&dyn ToSql],
    options: &QueryOptions,
    mut map_row: impl FnMut(&rusqlite::Row<'_>, usize) -> rusqlite::Result<T>,
) -> Result<DocPageView<T>> {
    let (items, total, gen_tok) = query_paged_raw(conn, sql, params, options, |q, b, s| {
        collect_typed_rows(conn, q, b, options.limit, s, &mut map_row)
    })?;
    Ok(doc_page_view(items, total, options, &gen_tok))
}

fn collect_typed_rows<T>(
    conn: &Connection,
    sql: &str,
    params: &[&dyn ToSql],
    limit: usize,
    strip: bool,
    map_row: &mut impl FnMut(&rusqlite::Row<'_>, usize) -> rusqlite::Result<T>,
) -> Result<(Vec<T>, Option<usize>)> {
    let (items, total, _) = collect_query_rows(
        conn,
        sql,
        params,
        limit,
        strip,
        col_key_bytes,
        &mut |row, (names, keys), start, avail| {
            let bytes =
                account_query_row(row, names, keys, start, RowMode::Structural, avail, None)?;
            Ok((map_row(row, start)?, bytes))
        },
    )?;
    Ok((items, total))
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

fn has_sqlite_code(err: &anyhow::Error, code: rusqlite::ErrorCode) -> bool {
    err.chain().any(|c| {
        matches!(
            c.downcast_ref::<rusqlite::Error>(),
            Some(rusqlite::Error::SqliteFailure(e, _)) if e.code == code
        )
    })
}

fn query_paged_raw<T>(
    conn: &Connection,
    sql: &str,
    params: &[&dyn ToSql],
    options: &QueryOptions,
    mut run_collect: impl FnMut(&str, &[&dyn ToSql], bool) -> Result<(Vec<T>, Option<usize>)>,
) -> Result<(Vec<T>, usize, String)> {
    let generation_tok = generation(conn, options)?;
    let limit = options.limit;
    let offset = options.offset;
    let mut bindings = params.to_vec();
    bindings.extend([&limit as &dyn ToSql, &offset as &dyn ToSql]);
    let bounded = format!(
        "SELECT COUNT(*) OVER() AS __acdd_total, _q.* FROM ({sql}\n) _q LIMIT ?{} OFFSET ?{}",
        params.len() + 1,
        params.len() + 2
    );
    match run_collect(&bounded, &bindings, true) {
        Ok((items, window_total)) => {
            let total = match window_total {
                Some(total) => total,
                None if items.is_empty() && options.offset > 0 => {
                    count(conn, &format!("SELECT count(*) FROM ({sql}\n)"), params)?
                }
                None => 0,
            };
            Ok((items, total, generation_tok))
        }
        Err(err) if has_sqlite_code(&err, rusqlite::ErrorCode::TooBig) => {
            // Window materialization packs all columns into one B-tree record and can hit
            // SQLITE_LIMIT_LENGTH before Rust's 8 MiB row check runs; retry without OVER().
            let paged = format!(
                "SELECT * FROM ({sql}\n) LIMIT ?{} OFFSET ?{}",
                params.len() + 1,
                params.len() + 2
            );
            let (items, _) = run_collect(&paged, &bindings, false).map_err(|fb| {
                if has_sqlite_code(&fb, rusqlite::ErrorCode::TooBig) {
                    IndexError::RowBudgetExceeded(QUERY_RESULT_TOO_LARGE.to_owned()).into()
                } else {
                    fb
                }
            })?;
            let total = count(conn, &format!("SELECT count(*) FROM ({sql}\n)"), params)?;
            Ok((items, total, generation_tok))
        }
        Err(err) => Err(err),
    }
}

fn query_with_mode(
    conn: &Connection,
    sql: &str,
    params: &[&dyn ToSql],
    options: &QueryOptions,
    mode: RowMode,
) -> Result<Value> {
    let (items, total, generation_tok) =
        query_paged_raw(conn, sql, params, options, |q, b, strip| {
            let (rows, window_total, _) = collect_rows(conn, q, b, options.limit, mode, strip)?;
            Ok((rows, window_total))
        })?;
    Ok(value(items, total, options, &generation_tok))
}

struct WatchdogState {
    next_id: u64,
    entries: BTreeMap<(Instant, u64), rusqlite::InterruptHandle>,
}

struct BudgetWatchdog {
    state: Mutex<WatchdogState>,
    cv: Condvar,
}

fn budget_watchdog() -> &'static Arc<BudgetWatchdog> {
    static WATCHDOG: OnceLock<Arc<BudgetWatchdog>> = OnceLock::new();
    WATCHDOG.get_or_init(|| {
        let wd = Arc::new(BudgetWatchdog {
            state: Mutex::new(WatchdogState {
                next_id: 1,
                entries: BTreeMap::new(),
            }),
            cv: Condvar::new(),
        });
        let bg = Arc::clone(&wd);
        std::thread::Builder::new()
            .name("acdd-query-budget".into())
            .spawn(move || {
                let mut guard = bg.state.lock().unwrap_or_else(|e| e.into_inner());
                loop {
                    let now = Instant::now();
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
pub struct ActiveBudget {
    deadline: Instant,
    duration: Duration,
    class: Option<QueryBudgetClass>,
}

#[derive(Default)]
struct BudgetRegistry {
    active: HashMap<usize, ActiveBudget>,
}

fn lock_registry() -> MutexGuard<'static, BudgetRegistry> {
    static REGISTRY: OnceLock<Mutex<BudgetRegistry>> = OnceLock::new();
    REGISTRY
        .get_or_init(|| Mutex::new(BudgetRegistry::default()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

pub(crate) struct QueryBudget<'a> {
    _conn: &'a Connection,
    conn_key: usize,
    active_duration: Duration,
    active_class: Option<QueryBudgetClass>,
    prev_budget: Option<ActiveBudget>,
    watch_key: Option<(Instant, u64)>,
    deadline: Instant,
}

impl<'a> QueryBudget<'a> {
    /// Returns the active budget snapshot for `conn` on this thread, for worker-lane handoff.
    pub(crate) fn active_snapshot(conn: &Connection) -> Option<ActiveBudget> {
        let conn_key = std::ptr::from_ref(conn) as usize;
        lock_registry().active.get(&conn_key).copied()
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
        if let Some(outer) = lock_registry().active.get(&conn_key).copied() {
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
    pub(crate) fn with_duration(conn: &'a Connection, duration: Duration) -> Self {
        Self::acquire(conn, duration, None)
    }

    fn acquire(conn: &'a Connection, duration: Duration, class: Option<QueryBudgetClass>) -> Self {
        let now = Instant::now();
        Self::acquire_at(
            conn,
            now.checked_add(duration).unwrap_or(now),
            duration,
            class,
        )
    }

    fn acquire_at(
        conn: &'a Connection,
        req: Instant,
        duration: Duration,
        class: Option<QueryBudgetClass>,
    ) -> Self {
        let conn_key = std::ptr::from_ref(conn) as usize;
        let prev_budget = lock_registry().active.get(&conn_key).copied();
        let (deadline, active_duration, active_class, installs_watch) = match prev_budget {
            Some(outer) if outer.deadline <= req => {
                (outer.deadline, outer.duration, outer.class, false)
            }
            _ => (req, duration, class, true),
        };
        #[cfg(any(test, feature = "test-support"))]
        record_budget_observation(conn, active_class, active_duration);
        lock_registry().active.insert(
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
        if has_sqlite_code(&err, rusqlite::ErrorCode::OperationInterrupted)
            && Instant::now() >= self.deadline
        {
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
        let mut reg = lock_registry();
        if let Some(prev) = self.prev_budget {
            reg.active.insert(self.conn_key, prev);
        } else {
            reg.active.remove(&self.conn_key);
        }
        drop(reg);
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
    lock_registry()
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
    duration: Duration,
    f: impl FnOnce() -> R,
) -> R {
    let _guard = QueryBudget::with_duration(conn, duration);
    f()
}

#[cfg(any(test, feature = "test-support"))]
type BudgetObs = (Option<QueryBudgetClass>, Duration);

#[cfg(any(test, feature = "test-support"))]
fn lock_observers() -> MutexGuard<'static, HashMap<String, Vec<BudgetObs>>> {
    static OBS: OnceLock<Mutex<HashMap<String, Vec<BudgetObs>>>> = OnceLock::new();
    OBS.get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

#[cfg(any(test, feature = "test-support"))]
fn record_budget_observation(
    conn: &Connection,
    class: Option<QueryBudgetClass>,
    duration: Duration,
) {
    if let Some(p) = conn.path() {
        if let Some(log) = lock_observers().get_mut(p) {
            log.push((class, duration));
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn capture_budget_acquisitions<R>(
    conn: &Connection,
    f: impl FnOnce() -> R,
) -> (R, Vec<BudgetObs>) {
    let key = conn.path().unwrap_or_default().to_owned();
    lock_observers().insert(key.clone(), Vec::new());
    let out = f();
    let log = lock_observers().remove(&key).unwrap_or_default();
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
    params: &[&dyn ToSql],
    limit: usize,
) -> Result<Vec<Value>> {
    rows_with_mode(conn, sql, params, limit, RowMode::Structural)
}

pub(crate) fn rows_with_mode(
    conn: &Connection,
    sql: &str,
    params: &[&dyn ToSql],
    limit: usize,
    mode: RowMode,
) -> Result<Vec<Value>> {
    Ok(collect_rows(conn, sql, params, limit, mode, false)?.0)
}

#[cfg(test)]
pub(crate) fn rows_with_mode_and_bytes(
    conn: &Connection,
    sql: &str,
    params: &[&dyn ToSql],
    limit: usize,
    mode: RowMode,
) -> Result<(Vec<Value>, usize)> {
    let (items, _, bytes) = collect_rows(conn, sql, params, limit, mode, false)?;
    Ok((items, bytes))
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

fn col_key_bytes(stmt: &rusqlite::Statement<'_>) -> (Vec<String>, Vec<usize>) {
    let names: Vec<String> = stmt.column_names().into_iter().map(str::to_owned).collect();
    let keys = names
        .iter()
        .map(|n| exact_json_str_bytes(n).saturating_add(1))
        .collect();
    (names, keys)
}

fn account_query_row(
    row: &rusqlite::Row<'_>,
    names: &[String],
    key_colon_bytes: &[usize],
    start_col: usize,
    mode: RowMode,
    avail: usize,
    mut out: Option<&mut Map<String, Value>>,
) -> Result<usize> {
    let (mut row_bytes, mut prop_count) = (2usize, 0usize);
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
            if let Some(map) = out.as_deref_mut() {
                map.entry(name.clone()).or_insert(Value::Null);
            }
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
        let (cell, val_bytes) = account_sqlite_cell(raw, json_col, out.is_some());
        if let (Some(map), Some(cell)) = (out.as_deref_mut(), cell) {
            map.insert(name.clone(), cell);
        }
        row_bytes = row_bytes.saturating_add(overhead).saturating_add(val_bytes);
        prop_count += 1;
        if row_bytes > avail {
            return Err(IndexError::RowBudgetExceeded(QUERY_RESULT_TOO_LARGE.to_owned()).into());
        }
    }
    Ok(row_bytes)
}

fn account_sqlite_cell(
    raw: ValueRef<'_>,
    json_col: bool,
    materialize: bool,
) -> (Option<Value>, usize) {
    match raw {
        ValueRef::Null => (materialize.then_some(Value::Null), 4),
        ValueRef::Integer(v) => (materialize.then(|| json!(v)), i64_decimal_len(v)),
        ValueRef::Real(v) => {
            let c = json!(v);
            let l = estimate_json_bytes(&c);
            (materialize.then_some(c), l)
        }
        ValueRef::Text(v) => {
            let s = String::from_utf8_lossy(v);
            if let Some(p) = json_col
                .then(|| serde_json::from_str::<Value>(&s).ok())
                .flatten()
            {
                let l = estimate_json_bytes(&p);
                return (materialize.then_some(p), l);
            }
            (materialize.then(|| json!(s)), exact_json_str_bytes(&s))
        }
        ValueRef::Blob(v) => (
            materialize.then(|| json!(hex::encode(v))),
            v.len().saturating_mul(2).saturating_add(2),
        ),
    }
}

fn collect_query_rows<T, Ctx>(
    conn: &Connection,
    sql: &str,
    params: &[&dyn ToSql],
    limit: usize,
    strip_leading_total: bool,
    init_ctx: impl FnOnce(&rusqlite::Statement<'_>) -> Ctx,
    map_row: &mut impl FnMut(&rusqlite::Row<'_>, &Ctx, usize, usize) -> Result<(T, usize)>,
) -> Result<(Vec<T>, Option<usize>, usize)> {
    if limit == 0 || limit > 500000 {
        bail!("internal row budget exceeded");
    }
    ensure!(sql.len() <= 64 * 1024, "SQL exceeds 64KiB");
    let budget = QueryBudget::inherit_or(conn, QueryBudgetClass::Interactive);
    budget.check()?;
    let mut statement = conn.prepare(sql)?;
    ensure!(statement.readonly(), "query must be read-only");
    let ctx = init_ctx(&statement);
    let start_col = usize::from(strip_leading_total && statement.column_count() > 0);
    let mut query = statement
        .query(params)
        .map_err(|err| budget.classify_err(err.into()))?;
    let (mut result, mut total_bytes, mut window_total) = (Vec::new(), 2usize, None);
    while let Some(row) = query.next().map_err(|e| budget.classify_err(e.into()))? {
        if strip_leading_total && window_total.is_none() {
            window_total = Some(usize::try_from(row.get_ref(0)?.as_i64()?)?);
        }
        let row_sep = usize::from(!result.is_empty());
        let avail = MAX_QUERY_RESULT_BYTES
            .saturating_sub(total_bytes)
            .saturating_sub(row_sep);
        let (row_obj, row_bytes) = map_row(row, &ctx, start_col, avail)?;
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

fn collect_rows(
    conn: &Connection,
    sql: &str,
    params: &[&dyn rusqlite::ToSql],
    limit: usize,
    mode: RowMode,
    strip: bool,
) -> Result<(Vec<Value>, Option<usize>, usize)> {
    collect_query_rows(
        conn,
        sql,
        params,
        limit,
        strip,
        col_key_bytes,
        &mut |row, (names, keys), start, avail| {
            let mut map = Map::new();
            let bytes = account_query_row(row, names, keys, start, mode, avail, Some(&mut map))?;
            Ok((Value::Object(map), bytes))
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn interrupt_err() -> anyhow::Error {
        rusqlite::Error::SqliteFailure(
            rusqlite::ffi::Error::new(rusqlite::ffi::SQLITE_INTERRUPT),
            None,
        )
        .into()
    }

    #[test]
    fn expired_budget_does_not_bleed_across_connections_on_same_thread() {
        let (conn_a, conn_b) = (
            Connection::open_in_memory().unwrap(),
            Connection::open_in_memory().unwrap(),
        );
        {
            let budget_a = QueryBudget::with_duration(&conn_a, Duration::ZERO);
            let classified = IndexError::from_anyhow(budget_a.classify_err(interrupt_err()));
            assert!(matches!(
                classified,
                IndexError::OperationInterrupted(ref intr) if intr.duration == Some(Duration::ZERO)
            ));
        }
        match IndexError::from_anyhow(interrupt_err()) {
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
                    let budget = QueryBudget::with_duration(&conn, Duration::ZERO);
                    let err = budget.check().unwrap_err();
                    assert!(matches!(
                        IndexError::from_anyhow(err),
                        IndexError::OperationInterrupted(ref intr) if intr.duration == Some(Duration::ZERO)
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
        let dur = Duration::from_millis(5);
        let budget = QueryBudget::with_duration(&conn, dur);
        let deadline = budget.deadline;
        conn.progress_handler(
            1,
            Some(move || {
                while Instant::now() < deadline {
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
