use crate::errors::{AcddError, ErrorCode};
use serde::de::{self, MapAccess, Visitor};
use serde::{Deserialize, Deserializer, Serialize, Serializer};
use std::borrow::Borrow;
use std::fmt;
use std::str::FromStr;

/// Error returned when parsing or validating an identifier, OID, cursor, or selector fails.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct IdError(String);

impl fmt::Display for IdError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for IdError {}

impl From<IdError> for AcddError {
    fn from(err: IdError) -> Self {
        AcddError::new(ErrorCode::WorkflowSchemaInvalid, err.0)
    }
}

/// Validate a non-empty bounded ASCII identifier composed of alphanumerics and `extra_chars`,
/// starting with an ASCII alphanumeric character.
fn validate_charset_ident(
    raw: &str,
    kind: &'static str,
    max_len: usize,
    extra_chars: &[u8],
) -> Result<(), IdError> {
    let bytes = raw.as_bytes();
    if bytes.is_empty() || bytes.len() > max_len {
        return Err(IdError(format!(
            "{kind} '{raw}' must be 1..={max_len} ASCII characters"
        )));
    }
    if !bytes[0].is_ascii_alphanumeric() {
        return Err(IdError(format!(
            "{kind} '{raw}' must start with an ASCII alphanumeric character"
        )));
    }
    if !bytes[1..]
        .iter()
        .all(|b| b.is_ascii_alphanumeric() || extra_chars.contains(b))
    {
        return Err(IdError(format!(
            "{kind} '{raw}' contains invalid characters"
        )));
    }
    Ok(())
}

/// Validate `^[A-Za-z0-9][A-Za-z0-9_-]{0,63}$`.
pub fn validate_standard_ident(raw: &str, kind: &'static str) -> Result<(), IdError> {
    validate_charset_ident(raw, kind, 64, b"_-")
}

#[cfg(test)]
pub(crate) fn is_valid_full_oid(raw: &str) -> bool {
    (raw.len() == 40 || raw.len() == 64)
        && raw.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'))
}

fn validate_full_oid(raw: &str, kind: &'static str) -> Result<(), IdError> {
    let valid = (raw.len() == 40 || raw.len() == 64)
        && raw.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if valid {
        Ok(())
    } else {
        Err(IdError(format!(
            "{kind} '{raw}' must be a strictly lowercase 40- or 64-character hexadecimal Git OID"
        )))
    }
}

/// Return whether `raw` is an acceptable CLI short Git hash prefix (`7..=64` ASCII hex digits).
pub(crate) fn is_valid_short_hex_prefix(raw: &str) -> bool {
    (7..=64).contains(&raw.len()) && raw.bytes().all(|b| b.is_ascii_hexdigit())
}

macro_rules! impl_validated_str_newtype {
    ($name:ident) => {
        impl $name {
            /// Return the validated identifier as a string slice.
            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl AsRef<str> for $name {
            fn as_ref(&self) -> &str {
                &self.0
            }
        }

        impl Borrow<str> for $name {
            fn borrow(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }

        impl FromStr for $name {
            type Err = IdError;

            fn from_str(s: &str) -> Result<Self, Self::Err> {
                Self::new(s)
            }
        }

        impl<'de> Deserialize<'de> for $name {
            fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
            where
                D: Deserializer<'de>,
            {
                let raw = String::deserialize(deserializer)?;
                Self::new(raw).map_err(de::Error::custom)
            }
        }
    };
}

macro_rules! define_ident_newtype {
    ($(#[$meta:meta])* $name:ident, $kind:expr) => {
        define_ident_newtype!($(#[$meta])* $name, $kind, 64, b"_-");
    };
    ($(#[$meta:meta])* $name:ident, $kind:expr, $max_len:expr, $extra_chars:expr) => {
        $(#[$meta])*
        #[derive(
            Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, schemars::JsonSchema,
        )]
        #[serde(transparent)]
        #[schemars(transparent)]
        pub struct $name(String);

        impl $name {
            /// Construct and validate a new identifier.
            pub fn new(raw: impl Into<String>) -> Result<Self, IdError> {
                let s = raw.into();
                validate_charset_ident(&s, $kind, $max_len, $extra_chars)?;
                Ok(Self(s))
            }
        }

        impl_validated_str_newtype!($name);
    };
}

define_ident_newtype!(
    /// Immutable unique identifier for an execution `Run`.
    RunId,
    "run_id"
);
define_ident_newtype!(
    /// Human-readable unique name for an execution `Run` within a workspace.
    RunName,
    "run_name"
);
define_ident_newtype!(
    /// Validated reference identifier for a task inside a `Run`.
    TaskRef,
    "task_ref"
);

/// Target of a task dependency edge: either an entire spec/run (`"*"` sentinel) or a validated [`TaskRef`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum DepTaskTarget {
    /// Whole-spec external dependency (`<spec_id>` or `<ws>/<spec_id>`), persisted as `"*"`.
    WholeSpec,
    /// Dependency targeting a specific task reference.
    Task(TaskRef),
}

impl DepTaskTarget {
    /// Persisted/wire sentinel representing a whole-spec dependency.
    const WHOLE_SPEC_SENTINEL: &'static str = "*";

    /// Parse a persisted or wire dependency target (`"*"` -> `WholeSpec`, otherwise validated [`TaskRef`]).
    pub fn parse(raw: impl Into<String>) -> Result<Self, IdError> {
        let s = raw.into();
        if s == Self::WHOLE_SPEC_SENTINEL {
            Ok(Self::WholeSpec)
        } else {
            TaskRef::new(s).map(Self::Task)
        }
    }

    /// Return the string representation (`"*"` for whole-spec, or the task ref).
    pub fn as_str(&self) -> &str {
        match self {
            Self::WholeSpec => Self::WHOLE_SPEC_SENTINEL,
            Self::Task(t) => t.as_str(),
        }
    }

    /// Return the inner [`TaskRef`] when this targets a specific task.
    pub fn task_ref(&self) -> Option<&TaskRef> {
        match self {
            Self::WholeSpec => None,
            Self::Task(t) => Some(t),
        }
    }
}

impl fmt::Display for DepTaskTarget {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

impl From<TaskRef> for DepTaskTarget {
    fn from(task_ref: TaskRef) -> Self {
        Self::Task(task_ref)
    }
}

impl PartialEq<TaskRef> for DepTaskTarget {
    fn eq(&self, other: &TaskRef) -> bool {
        matches!(self, Self::Task(t) if t == other)
    }
}

impl PartialEq<DepTaskTarget> for TaskRef {
    fn eq(&self, other: &DepTaskTarget) -> bool {
        matches!(other, DepTaskTarget::Task(t) if t == self)
    }
}

impl Serialize for DepTaskTarget {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for DepTaskTarget {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let s = String::deserialize(deserializer)?;
        Self::parse(s).map_err(serde::de::Error::custom)
    }
}

impl FromStr for DepTaskTarget {
    type Err = IdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Self::parse(s)
    }
}

impl schemars::JsonSchema for DepTaskTarget {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("DepTaskTarget")
    }
    fn inline_schema() -> bool {
        true
    }
    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        String::json_schema(generator)
    }
}
define_ident_newtype!(
    /// Validated reference identifier for a subtask inside a task.
    SubtaskRef,
    "subtask_ref"
);
define_ident_newtype!(
    /// Validated worker identity used for claims and independence checks.
    WorkerId,
    "worker_id"
);

define_ident_newtype!(
    /// Canonical execution-graph node identifier (`root:<gates>`, `task:<ref>[:<gates>]`, `tasks#<idx>`).
    NodeId,
    "node_id",
    256,
    b":._-#"
);
define_ident_newtype!(
    /// Canonical specification identifier (e.g. `LN-006-typed-domain-ids`, `GOAL-...`).
    SpecId,
    "spec_id",
    128,
    b"-_."
);
define_ident_newtype!(
    /// Canonical lint rule identifier (e.g. `syntax.swallowed_error`, `ARCH-TYPED-DOMAIN-ID`).
    RuleId,
    "rule_id",
    128,
    b".-_"
);
define_ident_newtype!(
    /// Canonical blackboard thread identifier (e.g. `tasks#0`, `root`, `design-review`).
    ThreadId,
    "thread_id",
    256,
    b":._-#"
);
define_ident_newtype!(
    /// Validated domain provider identifier (e.g. `code`, `docs`, `spec`).
    DomainId,
    "domain_id"
);
define_ident_newtype!(
    /// Validated configured command slot identifier (e.g. `build_check`, `verify_all`, `lint.fast`).
    CommandId,
    "command_id",
    64,
    b"_.-"
);
define_ident_newtype!(
    /// Validated domain action identifier (`<domain>.<action>`, up to `64 + '.' + 64 = 129` chars).
    ActionId,
    "action_id",
    129,
    b"_-."
);
define_ident_newtype!(
    /// Validated agent session identifier used for runner reuse tracking.
    SessionId,
    "session_id",
    256,
    b"_-.:/"
);

impl From<NodeId> for ThreadId {
    fn from(node_id: NodeId) -> Self {
        // Infallible: ThreadId matches NodeId's exact max length (256) and extra charset (":._-#").
        Self(node_id.0)
    }
}

/// Validated workflow/profile identifier (`base`, `code`, `default`, or relative path such as `.acdd/workflows/default.yaml`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, schemars::JsonSchema)]
#[serde(transparent)]
#[schemars(transparent)]
pub struct ProfileId(String);

impl ProfileId {
    /// Construct and validate a `ProfileId`.
    pub fn new(raw: impl Into<String>) -> Result<Self, IdError> {
        let s = raw.into();
        if s.is_empty() || s.len() > 256 || s.trim().is_empty() {
            return Err(IdError(format!(
                "profile_id '{s}' must be 1..=256 non-blank characters"
            )));
        }
        if s.chars().any(char::is_control) {
            return Err(IdError(format!(
                "profile_id '{s}' contains control characters"
            )));
        }
        Ok(Self(s))
    }
}

impl_validated_str_newtype!(ProfileId);

/// Validated `gate_nodes.gate_id` allowing reserved container sentinels (`__task__`, `__run__`) in addition to [`GateId`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, schemars::JsonSchema)]
#[serde(transparent)]
#[schemars(transparent)]
pub struct NodeGateId(String);

impl NodeGateId {
    /// Reserved sentinel for a task container node.
    pub const TASK_CONTAINER: &'static str = "__task__";
    /// Reserved sentinel for a run container node.
    const RUN_CONTAINER: &'static str = "__run__";

    /// Construct and validate a `NodeGateId`.
    pub fn new(raw: impl Into<String>) -> Result<Self, IdError> {
        let s = raw.into();
        if s == Self::TASK_CONTAINER || s == Self::RUN_CONTAINER {
            return Ok(Self(s));
        }
        if let Some(rest) = s.strip_prefix("tasks#") {
            if !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_digit()) {
                return Ok(Self(s));
            }
        }
        GateId::new(s).map(|g| Self(g.0))
    }

    /// Construct the reserved `__task__` container sentinel.
    pub fn task_container() -> Self {
        Self(Self::TASK_CONTAINER.to_owned())
    }
}

impl From<GateId> for NodeGateId {
    fn from(id: GateId) -> Self {
        Self(id.0)
    }
}

impl_validated_str_newtype!(NodeGateId);

/// Validated documentation section or spec document identifier (e.g. `doc:<path>:<index>`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, schemars::JsonSchema)]
#[serde(transparent)]
#[schemars(transparent)]
pub struct DocId(String);

impl DocId {
    /// Construct and validate a `DocId` (non-empty and free of NUL bytes).
    pub fn new(raw: impl Into<String>) -> Result<Self, IdError> {
        let s = raw.into();
        if s.is_empty() || s.contains('\0') {
            return Err(IdError(format!(
                "doc_id '{s}' must be non-empty and free of NUL bytes"
            )));
        }
        Ok(Self(s))
    }

    /// Construct a `DocId` from an already-validated internal string (panics if empty/NUL).
    pub fn from_trusted(raw: impl Into<String>) -> Self {
        Self::new(raw).expect("trusted doc_id must be non-empty and free of NUL bytes")
    }
}

impl_validated_str_newtype!(DocId);

/// Validated gate identifier forbidding reserved keywords (`__task__`, `__run__`, `__*`) and path/cursor separators.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, schemars::JsonSchema)]
#[serde(transparent)]
#[schemars(transparent)]
pub struct GateId(String);

impl GateId {
    /// Construct and validate a `GateId`.
    pub fn new(raw: impl Into<String>) -> Result<Self, IdError> {
        let s = raw.into();
        if s.chars().any(char::is_whitespace) || s.contains(['.', '/', ':']) {
            return Err(IdError(format!(
                "gate_id '{s}' must not contain '.', '/', ':', or whitespace"
            )));
        }
        if s == "__task__" || s == "__run__" || s.starts_with("__") {
            return Err(IdError(format!(
                "gate_id '{s}' uses a reserved identifier ('__*' prefix)"
            )));
        }
        validate_standard_ident(&s, "gate_id")?;
        Ok(Self(s))
    }
}

impl_validated_str_newtype!(GateId);

macro_rules! define_oid_newtype {
    ($(#[$meta:meta])* $name:ident, $kind:expr) => {
        $(#[$meta])*
        #[derive(
            Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, schemars::JsonSchema,
        )]
        #[serde(transparent)]
        #[schemars(transparent)]
        pub struct $name(String);

        impl $name {
            /// Construct and validate a full lowercase 40- or 64-hex Git OID.
            pub fn new(raw: impl Into<String>) -> Result<Self, IdError> {
                let s = raw.into();
                validate_full_oid(&s, $kind)?;
                Ok(Self(s))
            }

            /// Return the 7-character abbreviated prefix for human-facing inspection commands.
            pub fn short(&self) -> &str {
                &self.0[..7]
            }
        }

        impl_validated_str_newtype!($name);
    };
}

define_oid_newtype!(
    /// Full canonical lowercase SHA-1 (40 hex) or SHA-256 (64 hex) Git tree object ID.
    TreeOid,
    "tree_oid"
);
define_oid_newtype!(
    /// Full canonical lowercase SHA-1 (40 hex) or SHA-256 (64 hex) Git commit object ID.
    CommitOid,
    "commit_oid"
);
define_oid_newtype!(
    /// Full canonical lowercase SHA-1 (40 hex) or SHA-256 (64 hex) Git object ID (commit or tree).
    GitOid,
    "git_oid"
);

fn parse_gate_segments(raw: &str, context: &'static str) -> Result<Vec<GateId>, IdError> {
    if raw.is_empty() {
        return Err(IdError(format!("{context} cannot be empty")));
    }
    raw.split('.').map(GateId::new).collect()
}

fn join_gates(gates: &[GateId]) -> String {
    let mut out = String::new();
    for (idx, gate) in gates.iter().enumerate() {
        if idx > 0 {
            out.push('.');
        }
        out.push_str(gate.as_str());
    }
    out
}

/// Uniquely addresses a single gate node or task container in a `Run` graph.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, schemars::JsonSchema)]
pub enum NodeCursor {
    /// A root-level gate or container path (`<g1>.<g2>`).
    Root(Vec<GateId>),
    /// A task container (`<task_ref>`) or task gate path (`<task_ref>.<g1>.<g2>`).
    Task {
        /// Owning task reference.
        task: TaskRef,
        /// Nested gate path inside the task container (empty targets the task node itself).
        gates: Vec<GateId>,
    },
}

impl NodeCursor {
    /// Construct a validated root `NodeCursor` requiring at least one `GateId`.
    pub fn root(gates: Vec<GateId>) -> Result<Self, IdError> {
        if gates.is_empty() {
            return Err(IdError(
                "root NodeCursor requires at least one GateId".to_owned(),
            ));
        }
        Ok(Self::Root(gates))
    }

    /// Construct a task or task-gate `NodeCursor`.
    pub fn task(task: TaskRef, gates: Vec<GateId>) -> Self {
        Self::Task { task, gates }
    }

    /// Encode this cursor into the canonical database `gate_nodes.node_id` representation.
    ///
    /// - `Root([g1, g2])` -> `root:<g1>.<g2>`
    /// - `Task { task, gates: [] }` -> `task:<task_ref>`
    /// - `Task { task, gates: [g1, g2] }` -> `task:<task_ref>:<g1>.<g2>`
    pub fn to_node_id(&self) -> Result<String, IdError> {
        match self {
            Self::Root(gates) => {
                if gates.is_empty() {
                    return Err(IdError(
                        "root NodeCursor requires at least one GateId".to_owned(),
                    ));
                }
                Ok(format!("root:{}", join_gates(gates)))
            }
            Self::Task { task, gates } => {
                if gates.is_empty() {
                    Ok(format!("task:{task}"))
                } else {
                    Ok(format!("task:{task}:{}", join_gates(gates)))
                }
            }
        }
    }

    /// Decode a canonical database `gate_nodes.node_id` string into a `NodeCursor`.
    pub fn from_node_id(raw: &str) -> Result<Self, IdError> {
        if let Some(rest) = raw.strip_prefix("root:") {
            return Self::root(parse_gate_segments(rest, "root node_id")?);
        }
        if let Some(rest) = raw.strip_prefix("task:") {
            return match rest.split_once(':') {
                Some((task_raw, gates_raw)) => Ok(Self::Task {
                    task: TaskRef::new(task_raw)?,
                    gates: parse_gate_segments(gates_raw, "task gate node_id")?,
                }),
                None => Ok(Self::Task {
                    task: TaskRef::new(rest)?,
                    gates: Vec::new(),
                }),
            };
        }
        Err(IdError(format!(
            "invalid gate_nodes.node_id '{raw}'; expected 'root:<gates>' or 'task:<task_ref>[:<gates>]'"
        )))
    }

    /// Encode a `- tasks:` container block index (`tasks#<idx>`).
    pub fn tasks_block_node_id(idx: usize) -> String {
        format!("tasks#{idx}")
    }

    /// Decode a `- tasks:` container block node ID (`tasks#<idx>`).
    #[cfg(test)]
    pub fn parse_tasks_block_node_id(raw: &str) -> Option<usize> {
        raw.strip_prefix("tasks#")
            .and_then(|rest| rest.parse::<usize>().ok())
    }

    /// Parse a user/CLI cursor string using known task references to disambiguate `<task_ref>[.<gate>]` vs root gates.
    pub fn parse_with_task_lookup(
        raw: &str,
        is_task: impl Fn(&str) -> bool,
    ) -> Result<Self, IdError> {
        if raw.starts_with("root:") || raw.starts_with("task:") {
            return Self::from_node_id(raw);
        }
        if raw.is_empty() {
            return Err(IdError("NodeCursor cannot be empty".to_owned()));
        }
        let mut parts = raw.split('.');
        let first = parts
            .next()
            .ok_or_else(|| IdError("NodeCursor cannot be empty".to_owned()))?;
        let rest: Vec<&str> = parts.collect();
        if is_task(first) {
            let task = TaskRef::new(first)?;
            let gates = rest
                .into_iter()
                .map(GateId::new)
                .collect::<Result<Vec<_>, _>>()?;
            Ok(Self::Task { task, gates })
        } else {
            Self::root(parse_gate_segments(raw, "NodeCursor")?)
        }
    }
}

impl fmt::Display for NodeCursor {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Root(gates) => f.write_str(&join_gates(gates)),
            Self::Task { task, gates } => {
                if gates.is_empty() {
                    write!(f, "{task}")
                } else {
                    write!(f, "{task}.{}", join_gates(gates))
                }
            }
        }
    }
}

impl FromStr for NodeCursor {
    type Err = IdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if s.starts_with("root:") || s.starts_with("task:") {
            return Self::from_node_id(s);
        }
        Self::root(parse_gate_segments(s, "NodeCursor")?)
    }
}

impl<'de> Deserialize<'de> for NodeCursor {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct TaskCursorHelper {
            task: TaskRef,
            #[serde(default)]
            gates: Vec<GateId>,
        }

        struct NodeCursorVisitor;

        impl<'de> Visitor<'de> for NodeCursorVisitor {
            type Value = NodeCursor;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("a NodeCursor string or tagged enum {Root: [...]} / {Task: {...}}")
            }

            fn visit_str<E>(self, v: &str) -> Result<Self::Value, E>
            where
                E: de::Error,
            {
                NodeCursor::from_str(v).map_err(de::Error::custom)
            }

            fn visit_map<A>(self, mut map: A) -> Result<Self::Value, A::Error>
            where
                A: MapAccess<'de>,
            {
                let Some(key) = map.next_key::<String>()? else {
                    return Err(de::Error::custom("empty map for NodeCursor"));
                };
                let cursor = match key.as_str() {
                    "Root" => {
                        let gates: Vec<GateId> = map.next_value()?;
                        NodeCursor::root(gates).map_err(de::Error::custom)?
                    }
                    "Task" => {
                        let helper: TaskCursorHelper = map.next_value()?;
                        NodeCursor::Task {
                            task: helper.task,
                            gates: helper.gates,
                        }
                    }
                    other => {
                        return Err(de::Error::unknown_variant(other, &["Root", "Task"]));
                    }
                };
                if map.next_key::<String>()?.is_some() {
                    return Err(de::Error::custom("unexpected extra key in NodeCursor"));
                }
                Ok(cursor)
            }
        }

        deserializer.deserialize_any(NodeCursorVisitor)
    }
}

/// Gate reference selector used in `independent_from` and `gates_patch:` (`polish` or `"tasks.build"`).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum GateSelector {
    /// Local or root gate path (`polish` or `blueprint_synthesis.review`).
    Local(Vec<GateId>),
    /// Cross-task gate selector targeting a gate across all non-cancelled tasks (`tasks.build`).
    AllTasksGate(Vec<GateId>),
}

impl GateSelector {
    /// Construct a validated local `GateSelector` requiring at least one `GateId`.
    pub fn local(gates: Vec<GateId>) -> Result<Self, IdError> {
        if gates.is_empty() {
            return Err(IdError(
                "local GateSelector requires at least one GateId".to_owned(),
            ));
        }
        Ok(Self::Local(gates))
    }

    /// Construct a validated `AllTasksGate` selector requiring at least one `GateId`.
    pub fn all_tasks_gate(gates: Vec<GateId>) -> Result<Self, IdError> {
        if gates.is_empty() {
            return Err(IdError(
                "AllTasksGate selector requires at least one GateId after 'tasks.'".to_owned(),
            ));
        }
        Ok(Self::AllTasksGate(gates))
    }
}

impl fmt::Display for GateSelector {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Local(gates) => f.write_str(&join_gates(gates)),
            Self::AllTasksGate(gates) => write!(f, "tasks.{}", join_gates(gates)),
        }
    }
}

impl FromStr for GateSelector {
    type Err = IdError;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        if let Some(rest) = s.strip_prefix("tasks.") {
            return Self::all_tasks_gate(parse_gate_segments(rest, "AllTasksGate selector")?);
        }
        if s == "tasks" {
            return Err(IdError(
                "GateSelector 'tasks' must specify a child gate (e.g. 'tasks.build')".to_owned(),
            ));
        }
        Self::local(parse_gate_segments(s, "Local GateSelector")?)
    }
}

impl Serialize for GateSelector {
    fn serialize<S>(&self, serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_str(&self.to_string())
    }
}

impl<'de> Deserialize<'de> for GateSelector {
    fn deserialize<D>(deserializer: D) -> Result<Self, D::Error>
    where
        D: Deserializer<'de>,
    {
        let raw = String::deserialize(deserializer)?;
        Self::from_str(&raw).map_err(de::Error::custom)
    }
}

impl schemars::JsonSchema for GateSelector {
    fn schema_name() -> std::borrow::Cow<'static, str> {
        std::borrow::Cow::Borrowed("GateSelector")
    }

    fn inline_schema() -> bool {
        true
    }

    fn json_schema(generator: &mut schemars::SchemaGenerator) -> schemars::Schema {
        String::json_schema(generator)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_identifiers_validate_on_fromstr_and_deserialize() {
        let valid_cases = ["a", "A9", "AC-008", "worker_1", &"x".repeat(64)];
        let invalid_cases = [
            "",
            "-abc",
            "_abc",
            "has space",
            "has.dot",
            "has/slash",
            "has:colon",
            &"x".repeat(65),
        ];

        for raw in valid_cases {
            assert_eq!(RunId::from_str(raw).unwrap().as_str(), raw);
            assert_eq!(RunName::from_str(raw).unwrap().as_str(), raw);
            assert_eq!(TaskRef::from_str(raw).unwrap().as_str(), raw);
            assert_eq!(SubtaskRef::from_str(raw).unwrap().as_str(), raw);
            assert_eq!(WorkerId::from_str(raw).unwrap().as_str(), raw);

            let json = format!("\"{raw}\"");
            assert_eq!(serde_json::from_str::<RunId>(&json).unwrap().as_str(), raw);
            assert_eq!(
                serde_json::from_str::<TaskRef>(&json).unwrap().as_str(),
                raw
            );
            assert_eq!(
                serde_json::from_str::<WorkerId>(&json).unwrap().as_str(),
                raw
            );
        }

        for raw in invalid_cases {
            assert!(
                RunId::from_str(raw).is_err(),
                "expected RunId err for {raw:?}"
            );
            assert!(
                RunName::from_str(raw).is_err(),
                "expected RunName err for {raw:?}"
            );
            assert!(
                TaskRef::from_str(raw).is_err(),
                "expected TaskRef err for {raw:?}"
            );
            assert!(
                SubtaskRef::from_str(raw).is_err(),
                "expected SubtaskRef err for {raw:?}"
            );
            assert!(
                WorkerId::from_str(raw).is_err(),
                "expected WorkerId err for {raw:?}"
            );
            let json = serde_json::to_string(raw).unwrap();
            assert!(serde_json::from_str::<RunId>(&json).is_err());
        }
    }

    #[test]
    fn gate_id_rejects_reserved_words_and_separators() {
        let cases: &[(&str, bool)] = &[
            ("build", true),
            ("blueprint_synthesis", true),
            ("contract-review_1", true),
            ("tasks", true),
            ("__task__", false),
            ("__run__", false),
            ("__custom", false),
            ("a.b", false),
            ("a/b", false),
            ("a:b", false),
            ("a b", false),
            ("", false),
            ("-bad", false),
        ];

        for &(raw, expect_ok) in cases {
            assert_eq!(
                GateId::from_str(raw).is_ok(),
                expect_ok,
                "GateId::from_str({raw:?})"
            );
            let json = serde_json::to_string(raw).unwrap();
            assert_eq!(
                serde_json::from_str::<GateId>(&json).is_ok(),
                expect_ok,
                "GateId deserialize({raw:?})"
            );
        }
    }

    #[test]
    fn git_oids_enforce_strict_lowercase_hex_40_or_64() {
        let sha1_lower = "a".repeat(40);
        let sha256_lower = "0123456789abcdef".repeat(4);
        let sha1_upper = "A".repeat(40);
        let cases: &[(&str, bool, bool)] = &[
            (&sha1_lower, true, true),
            (&sha256_lower, true, true),
            (&sha1_upper, false, true),
            ("0123456", false, true),
            ("012345", false, false),
            ("0123456789abcdef0123456789abcdef0123456g", false, false),
        ];

        for &(raw, expect_full, expect_prefix) in cases {
            assert_eq!(is_valid_full_oid(raw), expect_full, "full oid {raw:?}");
            assert_eq!(
                TreeOid::from_str(raw).is_ok(),
                expect_full,
                "TreeOid({raw:?})"
            );
            assert_eq!(
                CommitOid::from_str(raw).is_ok(),
                expect_full,
                "CommitOid({raw:?})"
            );
            let json = serde_json::to_string(raw).unwrap();
            assert_eq!(serde_json::from_str::<TreeOid>(&json).is_ok(), expect_full);
            assert_eq!(
                is_valid_short_hex_prefix(raw),
                expect_prefix,
                "short prefix {raw:?}"
            );
        }
        assert_eq!(TreeOid::new(&sha1_lower).unwrap().short(), "aaaaaaa");
    }

    #[test]
    fn node_cursor_display_fromstr_node_id_and_serde() {
        let g = |s: &str| GateId::new(s).unwrap();
        let t = |s: &str| TaskRef::new(s).unwrap();

        let cases = [
            (
                NodeCursor::root(vec![g("blueprint_synthesis"), g("review")]).unwrap(),
                "blueprint_synthesis.review",
                "root:blueprint_synthesis.review",
            ),
            (NodeCursor::task(t("T1"), vec![]), "T1", "task:T1"),
            (
                NodeCursor::task(t("T1"), vec![g("build")]),
                "T1.build",
                "task:T1:build",
            ),
            (
                NodeCursor::task(t("T1"), vec![g("seam"), g("review")]),
                "T1.seam.review",
                "task:T1:seam.review",
            ),
        ];

        for (cursor, expected_display, expected_node_id) in cases {
            assert_eq!(cursor.to_string(), expected_display);
            assert_eq!(cursor.to_node_id().unwrap(), expected_node_id);
            assert_eq!(NodeCursor::from_node_id(expected_node_id).unwrap(), cursor);
            assert_eq!(NodeCursor::from_str(expected_node_id).unwrap(), cursor);

            let serialized = serde_json::to_string(&cursor).unwrap();
            let roundtrip: NodeCursor = serde_json::from_str(&serialized).unwrap();
            assert_eq!(roundtrip, cursor);
        }

        // Context-aware parse disambiguates task refs from root gates
        assert_eq!(
            NodeCursor::parse_with_task_lookup("T1.build", |seg| seg == "T1").unwrap(),
            NodeCursor::task(t("T1"), vec![g("build")])
        );
        assert_eq!(
            NodeCursor::parse_with_task_lookup("blueprint_synthesis.review", |seg| seg == "T1")
                .unwrap(),
            NodeCursor::root(vec![g("blueprint_synthesis"), g("review")]).unwrap()
        );

        // tasks#idx helpers & invalid node_ids
        assert_eq!(NodeCursor::tasks_block_node_id(0), "tasks#0");
        assert_eq!(NodeCursor::parse_tasks_block_node_id("tasks#2"), Some(2));
        assert!(NodeCursor::from_node_id("tasks#0").is_err());
        assert_eq!(
            NodeCursor::from_str("tasks.build").unwrap(),
            NodeCursor::root(vec![g("tasks"), g("build")]).unwrap()
        );
        assert!(serde_json::from_str::<NodeCursor>(r#"{"Root":[]}"#).is_err());
    }

    #[test]
    fn gate_selector_roundtrip_and_validation() {
        let g = |s: &str| GateId::new(s).unwrap();
        let cases: &[(&str, Option<GateSelector>)] = &[
            ("polish", Some(GateSelector::Local(vec![g("polish")]))),
            (
                "blueprint_synthesis.review",
                Some(GateSelector::Local(vec![
                    g("blueprint_synthesis"),
                    g("review"),
                ])),
            ),
            (
                "tasks.build",
                Some(GateSelector::AllTasksGate(vec![g("build")])),
            ),
            (
                "tasks.seam.review",
                Some(GateSelector::AllTasksGate(vec![g("seam"), g("review")])),
            ),
            ("tasks", None),
            ("tasks.", None),
            (
                "tasks.tasks",
                Some(GateSelector::AllTasksGate(vec![g("tasks")])),
            ),
            ("", None),
            (".polish", None),
        ];

        for (raw, expected) in cases {
            let parsed = GateSelector::from_str(raw);
            match expected {
                Some(sel) => {
                    assert_eq!(&parsed.unwrap(), sel);
                    assert_eq!(sel.to_string(), *raw);
                    let json = serde_json::to_string(sel).unwrap();
                    assert_eq!(json, format!("\"{raw}\""));
                    assert_eq!(&serde_json::from_str::<GateSelector>(&json).unwrap(), sel);
                }
                None => {
                    assert!(parsed.is_err(), "expected err for {raw:?}");
                    let json = serde_json::to_string(raw).unwrap();
                    assert!(serde_json::from_str::<GateSelector>(&json).is_err());
                }
            }
        }
    }

    #[test]
    fn extended_domain_ids_validate_real_formats_and_roundtrip_json() {
        for raw in [
            "root:blueprint_synthesis.review",
            "task:T1",
            "task:AC-008:build",
            "tasks#0",
            "root",
        ] {
            let id = NodeId::from_str(raw).unwrap();
            assert_eq!(id.as_str(), raw);
            let json = serde_json::to_string(&id).unwrap();
            assert_eq!(json, format!("\"{raw}\""));
            assert_eq!(serde_json::from_str::<NodeId>(&json).unwrap(), id);
        }
        for bad in ["", "-bad", "has space", "a/b"] {
            assert!(NodeId::from_str(bad).is_err(), "NodeId({bad:?})");
        }

        for raw in [
            "LN-006-typed-domain-ids",
            "PF-007",
            "GOAL-goal-20261220153325-741811-1",
            "spec_1.v2",
        ] {
            let id = SpecId::from_str(raw).unwrap();
            assert_eq!(id.as_str(), raw);
            assert_eq!(
                serde_json::from_str::<SpecId>(&serde_json::to_string(&id).unwrap()).unwrap(),
                id
            );
        }
        for bad in ["", "-bad", "a:b", "a/b", "a b"] {
            assert!(SpecId::from_str(bad).is_err(), "SpecId({bad:?})");
        }

        for raw in ["syntax.swallowed_error", "ARCH-TYPED-DOMAIN-ID", "rule_1"] {
            let id = RuleId::from_str(raw).unwrap();
            assert_eq!(id.as_str(), raw);
            assert_eq!(
                serde_json::from_str::<RuleId>(&serde_json::to_string(&id).unwrap()).unwrap(),
                id
            );
        }
        for bad in ["", ".bad", "a:b", "a/b", "a b"] {
            assert!(RuleId::from_str(bad).is_err(), "RuleId({bad:?})");
        }

        for raw in ["tasks#0", "root", "task:T1", "design-review_1"] {
            let id = ThreadId::from_str(raw).unwrap();
            assert_eq!(id.as_str(), raw);
            assert_eq!(
                serde_json::from_str::<ThreadId>(&serde_json::to_string(&id).unwrap()).unwrap(),
                id
            );
        }
        for bad in ["", "#bad", "a/b", "a b"] {
            assert!(ThreadId::from_str(bad).is_err(), "ThreadId({bad:?})");
        }

        let long_raw = format!("task:{}", "a".repeat(195));
        assert_eq!(long_raw.len(), 200);
        let long_node = NodeId::new(long_raw.clone()).unwrap();
        let long_thread = ThreadId::from(long_node);
        assert_eq!(long_thread.as_str(), long_raw);

        let max_action = format!("{}.{}", "d".repeat(64), "a".repeat(64));
        assert_eq!(max_action.len(), 129);
        assert_eq!(
            ActionId::from_str(&max_action).unwrap().as_str(),
            max_action
        );
        let over_max_action = format!("{}.{}", "d".repeat(64), "a".repeat(65));
        assert!(ActionId::from_str(&over_max_action).is_err());

        for raw in ["*", "T1"] {
            let p = DepTaskTarget::from_str(raw).unwrap();
            assert_eq!(
                serde_json::from_str::<DepTaskTarget>(&serde_json::to_string(&p).unwrap()).unwrap(),
                p
            );
        }
        assert!(DepTaskTarget::from_str("bad ref!").is_err());
        assert_eq!(
            schemars::schema_for!(DepTaskTarget).as_object().unwrap()["type"],
            "string"
        );
    }
}
