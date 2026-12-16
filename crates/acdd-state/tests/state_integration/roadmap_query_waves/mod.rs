pub(super) use super::common::*;
pub(super) use acdd_core::config::SpecConfig;
pub(super) use acdd_core::contracts::ids::{RunName, WorkerId};
pub(super) use acdd_core::errors::{AcddError, ErrorCode};
pub(super) use acdd_core::ports::CompositeDomainProvider;
pub(super) use acdd_state::store::traits::{StateBackend, StateReader};
pub(super) use acdd_state::types::SubmitAction;
pub(super) use acdd_state::usecases::dto::{NextReq, RoadmapResp, StartReq, SubmitReq};
pub(super) use acdd_state::usecases::StateEngineConfig;
pub(super) use acdd_state::usecases::{
    RoadmapReq, StateCommand, StateEngine, StateQuery, StateQueryEngine, StateQueryOutput,
};
pub(super) use std::fs;
pub(super) use std::path::{Path, PathBuf};
pub(super) use std::process::Stdio;
pub(super) use std::sync::Arc;
pub(super) use tempfile::TempDir;

mod multi_run_and_next;
mod overlay_and_dedup;
mod worktree_and_sync;

pub(super) fn plans_collection_cfg() -> SpecConfig {
    SpecConfig {
        paths: vec!["docs/plans".to_owned()],
        prefixes: vec!["PLAN".to_owned()],
        ..Default::default()
    }
}

pub(super) fn ext_collection_cfg(path: &str) -> SpecConfig {
    SpecConfig {
        path: Some(path.to_owned()),
        ..Default::default()
    }
}

pub(super) fn with_ext_collection(cfg: &mut StateEngineConfig, glob: &str) {
    cfg.spec_collections
        .insert("ext".to_owned(), ext_collection_cfg(glob));
}

pub(super) fn write_spec(root: &Path, rel: &str, content: &str) {
    let path = root.join(rel);
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).unwrap();
    }
    fs::write(path, content).unwrap();
}

pub(super) fn git_commit_all(root: &Path, message: &str) {
    git_ok(root, &["add", "-A"]);
    git_ok(root, &["commit", "-m", message]);
}

pub(super) fn roadmap_query(engine: &StateQueryEngine, req: RoadmapReq) -> RoadmapResp {
    match engine.query(StateQuery::Roadmap(req)).unwrap() {
        StateQueryOutput::Roadmap(r) => *r,
        other => panic!("expected Roadmap, got {other:?}"),
    }
}

pub(super) fn roadmap_query_err(engine: &StateQueryEngine, req: RoadmapReq) -> AcddError {
    engine.query(StateQuery::Roadmap(req)).unwrap_err()
}

pub(super) fn submit_pass(engine: &StateEngine, run_id: &str, node: &str, worker: &str) {
    claim_node(engine, run_id, node, worker, None, false, false, None).unwrap();
    engine
        .execute(StateCommand::Submit(Box::new(SubmitReq {
            run: Some(run_id.to_owned()),
            node: node.to_owned(),
            action: SubmitAction::Pass,
            worker_id: WorkerId::new(worker).unwrap(),
            claim_revision: None,
            test_target: None,
            rejection_findings: None,
            custom_evidence: None,
            verified_invariants: Vec::new(),
            summary: None,
            allow_main: false,
            worktree: None,
        })))
        .unwrap();
}

pub(super) fn complete_task_build_deliver(engine: &StateEngine, run_id: &str, worker: &str) {
    for gate in ["T-01.build", "T-01.deliver"] {
        submit_pass(engine, run_id, gate, worker);
    }
}

pub(super) fn mock_provider() -> Arc<CompositeDomainProvider> {
    let (_, p) = build_provider_with_mock(
        &base_config(make_temp_dir("roadmap-mock-provider").path()).modules,
    );
    p
}

pub(super) fn roadmap_engine(
    root: &Path,
    provider: Arc<CompositeDomainProvider>,
) -> StateQueryEngine {
    StateQueryEngine::open_read_only(base_config(root), provider).unwrap()
}

pub(super) fn wave_spec_ids(resp: &RoadmapResp) -> Vec<&str> {
    resp.waves
        .iter()
        .flat_map(|w| w.specs.iter().map(|s| s.spec_id.as_str()))
        .collect()
}

pub(super) fn git_index_nonutf8_archive(root: &Path, relpath: &[u8]) {
    fs::create_dir_all(root.join("docs/milestones")).unwrap();
    let _ = init_git_repo(root, "main");
    let blob_out = std::process::Command::new("git")
        .args(["hash-object", "-w", "--stdin"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            use std::io::Write;
            child.stdin.take().unwrap().write_all(b"# bad\n").unwrap();
            child.wait_with_output()
        })
        .unwrap();
    assert!(blob_out.status.success());
    let blob_oid = String::from_utf8(blob_out.stdout)
        .unwrap()
        .trim()
        .to_owned();
    let mut idx_child = std::process::Command::new("git")
        .args(["update-index", "--index-info"])
        .current_dir(root)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    {
        use std::io::Write;
        let mut line = format!("100644 {blob_oid}\t").into_bytes();
        line.extend_from_slice(relpath);
        line.push(b'\n');
        idx_child.stdin.take().unwrap().write_all(&line).unwrap();
    }
    assert!(idx_child.wait().unwrap().success());
    git_ok(root, &["commit", "-m", "non-utf8 archive path"]);
}
