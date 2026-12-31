//! Direct-decode handlers for all 10 `AnalyzeMode` payloads, `WorktreeDiff` fencing, and `Score`.

use super::codec::{open_reader, paged_with_gen, storage_err};
use acdd_code::spectrum::analyze::{
    score_suggest::{self, RuleSuggestion},
    AnalyzeRequest,
};
use acdd_core::contracts::facts::AnalyzeMode;
use acdd_core::errors::AcddError;
use acdd_core::format::hash::sha256_serde_json_hex;
use acdd_core::ports::code_client::analyze::WorktreeDiffAnalyzeView;
use acdd_core::ports::code_client::{
    AnalyzePayload, AnalyzeResultView, CodeResponse, RuleSuggestionView, ScoreResultView,
};
use acdd_core::response::{Detail, QueryOptions, ResponsePolicy};
use serde::Serialize;
use std::path::Path;

pub(super) struct AnalyzeDetailArgs<'a> {
    pub mode: AnalyzeMode,
    pub target: &'a str,
    pub to: Option<&'a str>,
    pub include_cycles: Option<bool>,
    pub base: Option<&'a str>,
    pub limit: Option<usize>,
    pub offset: Option<usize>,
    pub generation: Option<&'a str>,
    pub detail: Option<&'a str>,
}

#[derive(Serialize)]
struct WorktreeFingerprintState<'a> {
    path: &'a str,
    head: Option<&'a str>,
    overlay_status: &'a str,
    #[serde(rename = "base_tree_oid")]
    base_tree_anchor: Option<&'a str>,
    changed_files: Vec<(&'a str, &'a str)>,
}

#[derive(Serialize)]
struct WorktreeDiffFingerprint<'a> {
    reader_gen: &'a str,
    target: &'a str,
    primary_root: Option<&'a str>,
    #[serde(rename = "base_tree_oid")]
    base_tree_anchor: Option<&'a str>,
    worktrees: Vec<WorktreeFingerprintState<'a>>,
}

fn worktree_diff_fingerprint(
    reader_gen: &str,
    view: &WorktreeDiffAnalyzeView,
) -> Result<String, AcddError> {
    let worktrees = view
        .worktrees
        .iter()
        .map(|wt| WorktreeFingerprintState {
            path: &wt.path,
            head: wt.head.as_deref(),
            overlay_status: &wt.overlay_status,
            base_tree_anchor: wt.base_tree_anchor.as_deref(),
            changed_files: wt
                .changed_files
                .iter()
                .map(|f| (f.path.as_str(), f.status.as_str()))
                .collect(),
        })
        .collect();
    sha256_serde_json_hex(&WorktreeDiffFingerprint {
        reader_gen,
        target: &view.target,
        primary_root: view.primary_root.as_deref(),
        base_tree_anchor: view.base_tree_anchor.as_deref(),
        worktrees,
    })
    .map_err(storage_err)
}

pub(super) fn handle_analyze_detail(
    root: &Path,
    db: &Path,
    args: AnalyzeDetailArgs<'_>,
) -> Result<CodeResponse, AcddError> {
    let reader = open_reader(db, root)?;
    if args.mode == AnalyzeMode::WorktreeDiff {
        if args.offset.unwrap_or(0) > 0 && args.generation.is_none() {
            return Err(storage_err(
                "continuation requires generation from the previous page",
            ));
        }
        let base_page =
            QueryOptions::resolve(&ResponsePolicy::default(), args.limit, 0, None, None)?;
        let reader_gen = reader.generation(&base_page).map_err(storage_err)?;
        let req = AnalyzeRequest {
            mode: AnalyzeMode::WorktreeDiff,
            target: args.target,
            to: args.to,
            include_cycles: args.include_cycles,
            page: &base_page,
            root: Some(root),
            base: args.base,
            policy: None,
            lint: None,
        };
        let result = reader.analyze_with_mode(&req).map_err(storage_err)?;
        let AnalyzePayload::WorktreeDiff(view) = result.payload else {
            return Err(storage_err("unexpected non-worktree_diff analyze payload"));
        };
        let fingerprint = worktree_diff_fingerprint(&reader_gen, &view)?;
        if let Some(prev) = args.generation {
            if !(prev.len() >= 8 && fingerprint.starts_with(prev)) {
                return Err(storage_err(
                    "worktree_diff generation changed; restart at offset 0 without generation",
                ));
            }
        }
        return Ok(CodeResponse::AnalyzeDetail(AnalyzeResultView {
            generation: fingerprint,
            payload: AnalyzePayload::WorktreeDiff(view),
        }));
    }

    let (adapter, lint_cfg) = acdd_code::scanner::load_workspace(root, None)?;
    let lint_opt = adapter.modules.is_enabled("lint").then_some(&lint_cfg);
    let detail = match args.detail.map(str::trim).filter(|s| !s.is_empty()) {
        Some(s) if s.eq_ignore_ascii_case("full") => Some(Detail::Full),
        Some(s) if s.eq_ignore_ascii_case("compact") => Some(Detail::Compact),
        _ => None,
    };
    let page = QueryOptions::resolve(
        &adapter.response,
        args.limit,
        args.offset.unwrap_or(0),
        detail,
        args.generation.map(str::to_owned),
    )?;
    let code_db_rel = db
        .strip_prefix(root)
        .ok()
        .and_then(|p| p.to_str())
        .unwrap_or(".acdd/code-map.sqlite");
    let path_policy = acdd_core::path_policy::WorkspacePathPolicy::from_workspace_config(
        &adapter.state_db,
        code_db_rel,
        Vec::new(),
    );
    let req = AnalyzeRequest {
        mode: args.mode,
        target: args.target,
        to: args.to,
        include_cycles: args.include_cycles,
        page: &page,
        root: Some(root),
        base: args.base,
        policy: Some(&path_policy),
        lint: lint_opt,
    };
    if args.mode == AnalyzeMode::Score {
        let scorecard = reader.analyze_score(&req).map_err(storage_err)?.into_view();
        return Ok(CodeResponse::AnalyzeDetail(AnalyzeResultView {
            generation: scorecard.generation.clone(),
            payload: AnalyzePayload::Score(scorecard),
        }));
    }
    let result = reader.analyze_with_mode(&req).map_err(storage_err)?;
    Ok(CodeResponse::AnalyzeDetail(result))
}

pub(super) fn handle_score(
    root: &Path,
    db: &Path,
    target: &str,
    include_suggestions: bool,
    limit: Option<usize>,
) -> Result<CodeResponse, AcddError> {
    let reader = open_reader(db, root)?;
    let omit_hotspots = limit == Some(0);
    let page = paged_with_gen(limit.filter(|&n| n > 0), None, None)?;
    let req = AnalyzeRequest {
        mode: AnalyzeMode::Score,
        target,
        to: None,
        include_cycles: None,
        page: &page,
        root: Some(root),
        base: None,
        policy: None,
        lint: None,
    };
    let card = reader.analyze_score(&req).map_err(storage_err)?;
    let suggestions: Vec<RuleSuggestionView> = if include_suggestions {
        score_suggest::suggest_rules(&card)
            .map_err(storage_err)?
            .into_iter()
            .map(RuleSuggestion::into_view)
            .collect()
    } else {
        Vec::new()
    };
    let mut scorecard = card.into_view();
    if omit_hotspots {
        scorecard.hotspots.clear();
    }
    Ok(CodeResponse::Score(ScoreResultView {
        scorecard,
        suggestions,
    }))
}
