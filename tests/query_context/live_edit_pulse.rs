use crate::common::Workspace;
use crate::{reader, writer};
use acdd_code::lint_contract::{
    ArchRuleKind, ArchRuleSpec, ArchitectureConfig, AstPatternSpec, CommonSettings, LintCategory,
    LintSeverity, ZoneSelector,
};
use acdd_code::reader::codemap::LockedCodeMapSession;
use acdd_code::reader::edit_pulse::types::EditPulseFinding;
use acdd_code::reader::{codemap::evaluate_edit_pulse, edit_pulse::EditPulseRequest};
use acdd_code::semantic::typed_facts::{
    decode_statement_skeleton_tuples, decode_statement_skeletons,
};
use acdd_code::spectrum::lint::LintRequest;
use acdd_code::store::cache::exclusive_lock;
use acdd_core::path_policy::WorkspacePathPolicy;
use acdd_core::platform::lock::acquire_exclusive_bounded;
use acdd_core::response::{QueryOptions, ResponsePolicy};
use rusqlite::Connection;
#[cfg(unix)]
use std::ffi::CString;
use std::fs;
#[cfg(unix)]
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

fn encode_v1_skeletons_from_v2(v2_blob: &[u8]) -> Vec<u8> {
    let tuples = decode_statement_skeleton_tuples(v2_blob).expect("v2 skeleton blob");
    let mut out = Vec::from(b"ACDD-STMT-SKELETONS\0\x01".as_slice());
    out.extend_from_slice(&u32::try_from(tuples.len()).unwrap().to_le_bytes());
    for (node_id, stmts) in tuples {
        out.extend_from_slice(&u32::try_from(node_id.len()).unwrap().to_le_bytes());
        out.extend_from_slice(node_id.as_bytes());
        out.extend_from_slice(&u32::try_from(stmts.len()).unwrap().to_le_bytes());
        for s in stmts {
            out.extend_from_slice(&s.skeleton_hash.to_le_bytes());
        }
    }
    out
}

const OMITTED_LINT_KINDS: &[&str] = &[
    "dead_tails",
    "dangling_calls",
    "cycles",
    "forbid_cycles",
    "must_implement",
    "boundary_entry",
];

#[cfg(unix)]
struct PermissionGuard {
    path: PathBuf,
    prev_mode: u32,
}

#[cfg(unix)]
impl PermissionGuard {
    fn chmod(path: &Path, mode: u32) -> std::io::Result<Self> {
        let prev_mode = fs::metadata(path)?.permissions().mode();
        fs::set_permissions(path, fs::Permissions::from_mode(mode))?;
        Ok(Self {
            path: path.to_path_buf(),
            prev_mode,
        })
    }
}

#[cfg(unix)]
impl Drop for PermissionGuard {
    fn drop(&mut self) {
        if let Err(error) =
            fs::set_permissions(&self.path, fs::Permissions::from_mode(self.prev_mode))
        {
            if !std::thread::panicking() {
                panic!("could not restore {}: {error}", self.path.display());
            }
        }
    }
}

#[cfg(unix)]
fn create_fifo(path: &Path) {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    crate::common::remove_file_if_exists(path);
    let c_path = CString::new(path.to_str().expect("utf8 fifo path")).unwrap();
    let rc = unsafe { libc::mkfifo(c_path.as_ptr(), 0o600) };
    assert_eq!(rc, 0, "mkfifo failed for {}", path.display());
}

fn rule(
    id: &str,
    severity: LintSeverity,
    kind: ArchRuleKind,
    from: Option<ZoneSelector>,
    to: Option<ZoneSelector>,
) -> ArchRuleSpec {
    ArchRuleSpec {
        id: id.into(),
        common: CommonSettings {
            severity: Some(severity),
            ..Default::default()
        },
        kind,
        from,
        to,
        owner_paths: vec![],
        entrypoints: vec![],
        zones: vec![],
        depth: None,
        edge_kinds: vec![],
        confidences: vec![],
        in_loop: None,
        consistent_param_types: false,
        forbid_external_symbols: Vec::new(),
        ast_pattern: None,
        include_tests: false,
        message: Some(id.into()),
        fix: None,
        examples: None,
    }
}

fn zone_paths(paths: &[&str]) -> ZoneSelector {
    ZoneSelector {
        paths: paths.iter().map(|p| (*p).into()).collect(),
        ..Default::default()
    }
}

fn seeded_lib_workspace(extra_files: &[(&str, &str)]) -> Workspace {
    let ws = Workspace::new();
    let mut mod_decls = String::new();
    for i in 1..=14 {
        let name = format!("m{i:02}");
        mod_decls.push_str(&format!("pub mod {name};\n"));
        ws.write(
            format!("src/{name}.rs"),
            &format!("pub fn f_{name}(v: i32) -> i32 {{ v + {i} }}\n"),
        );
    }
    ws.write("src/lib.rs", &mod_decls);
    ws.write_all(extra_files);
    ws
}

fn assert_pulse_priority_and_omissions(findings: &[EditPulseFinding], lines: &[String]) {
    assert!(lines.len() <= 6, "pulse lines must cap at 6: {lines:?}");
    for w in findings.windows(2) {
        assert!(
            w[0].priority <= w[1].priority,
            "findings out of priority order: {:?} before {:?}",
            w[0],
            w[1]
        );
    }
    for f in findings {
        assert!(
            !OMITTED_LINT_KINDS.contains(&f.kind.as_str()),
            "unexpected global-only kind `{}` in edit pulse",
            f.kind
        );
    }
}

#[path = "live_edit_pulse/arch_rules_and_signatures.rs"]
mod arch_rules_and_signatures;
#[path = "live_edit_pulse/ratchets.rs"]
mod ratchets;
#[path = "live_edit_pulse/snapshot_and_fast_path.rs"]
mod snapshot_and_fast_path;
