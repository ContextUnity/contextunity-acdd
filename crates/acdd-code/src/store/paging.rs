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
    let total: i64 = statement.query_row(params, |r| r.get(0))?;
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

thread_local! {
    static ACTIVE_BUDGETS: std::cell::RefCell<std::collections::HashMap<usize, ActiveBudget>> =
        std::cell::RefCell::new(std::collections::HashMap::new());
    static LAST_EXPIRED_BUDGET: std::cell::Cell<Option<(std::time::Duration, Option<QueryBudgetClass>)>> =
        const { std::cell::Cell::new(None) };
}

pub(crate) fn take_last_expired_budget() -> Option<(std::time::Duration, Option<QueryBudgetClass>)>
{
    LAST_EXPIRED_BUDGET.with(std::cell::Cell::take)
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
        ACTIVE_BUDGETS.with(|m| m.borrow().get(&conn_key).copied())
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
        if let Some(outer) = ACTIVE_BUDGETS.with(|m| m.borrow().get(&conn_key).copied()) {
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
        let prev_budget = ACTIVE_BUDGETS.with(|m| m.borrow().get(&conn_key).copied());
        if prev_budget.is_none() {
            LAST_EXPIRED_BUDGET.with(|c| c.set(None));
        }
        let (deadline, active_duration, active_class, installs_watch) = match prev_budget {
            Some(outer) if outer.deadline <= req => {
                (outer.deadline, outer.duration, outer.class, false)
            }
            _ => (req, duration, class, true),
        };
        #[cfg(any(test, feature = "test-support"))]
        record_budget_observation(conn, active_class, active_duration);
        ACTIVE_BUDGETS.with(|m| {
            m.borrow_mut().insert(
                conn_key,
                ActiveBudget {
                    deadline,
                    duration: active_duration,
                    class: active_class,
                },
            );
        });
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
}

impl Drop for QueryBudget<'_> {
    fn drop(&mut self) {
        if std::time::Instant::now() >= self.deadline {
            LAST_EXPIRED_BUDGET.with(|c| c.set(Some((self.active_duration, self.active_class))));
        }
        ACTIVE_BUDGETS.with(|m| {
            let mut map = m.borrow_mut();
            match self.prev_budget {
                Some(prev) => {
                    map.insert(self.conn_key, prev);
                }
                None => {
                    map.remove(&self.conn_key);
                }
            }
        });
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
    ACTIVE_BUDGETS.with(|m| {
        m.borrow().get(&conn_key).map(|b| QueryBudgetSnapshot {
            deadline: b.deadline,
            duration: b.duration,
            class: b.class,
        })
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
    let mut query = statement.query(params)?;
    let (mut result, mut total_bytes, mut window_total) = (Vec::new(), 2usize, None);

    while let Some(row) = query.next()? {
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
