//! Direct-decode handlers for all 10 `AnalyzeMode` payloads, `WorktreeDiff` fencing, and `Score`.

use super::codec::{decode_typed, open_reader, paged_with_gen, storage_err};
use acdd_code::spectrum::analyze::{score_suggest, AnalyzeRequest};
use acdd_core::contracts::facts::AnalyzeMode;
use acdd_core::errors::AcddError;
use acdd_core::format::hash::sha256_serde_json_hex;
use acdd_core::ports::code_client::analyze::WorktreeDiffAnalyzeView;
use acdd_core::ports::code_client::{
    AnalyzePayload, AnalyzeResultView, CodeResponse, RuleSuggestionView, ScoreResultView,
    ScorecardView,
};
use acdd_core::response::{QueryOptions, ResponsePolicy};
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
        let raw = reader.analyze_with_mode(&req).map_err(storage_err)?;
        let view: WorktreeDiffAnalyzeView = decode_typed(raw, "analyze worktree_diff")?;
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

    let page = paged_with_gen(args.limit, args.offset, args.generation)?;
    let req = AnalyzeRequest {
        mode: args.mode,
        target: args.target,
        to: args.to,
        include_cycles: args.include_cycles,
        page: &page,
        root: Some(root),
        base: args.base,
        policy: None,
        lint: None,
    };
    if args.mode == AnalyzeMode::Score {
        let card = reader.analyze_score(&req).map_err(storage_err)?;
        let scorecard: ScorecardView = decode_typed(&card, "scorecard")?;
        return Ok(CodeResponse::AnalyzeDetail(AnalyzeResultView {
            generation: scorecard.generation.clone(),
            payload: AnalyzePayload::Score(scorecard),
        }));
    }
    let raw = reader.analyze_with_mode(&req).map_err(storage_err)?;
    let (generation, payload) = match args.mode {
        AnalyzeMode::Hotspots => {
            let v: acdd_core::ports::code_client::analyze::HotspotsAnalyzeView =
                decode_typed(raw, "analyze hotspots")?;
            (v.generation.clone(), AnalyzePayload::Hotspots(v))
        }
        AnalyzeMode::Boundary => {
            let v: acdd_core::ports::code_client::analyze::BoundaryAnalyzeView =
                decode_typed(raw, "analyze boundary")?;
            (v.generation.clone(), AnalyzePayload::Boundary(v))
        }
        AnalyzeMode::Entrypoints => {
            let v: acdd_core::ports::code_client::analyze::EntrypointsAnalyzeView =
                decode_typed(raw, "analyze entrypoints")?;
            (v.generation.clone(), AnalyzePayload::Entrypoints(v))
        }
        AnalyzeMode::FileDomains => {
            let v: acdd_core::ports::code_client::analyze::FileDomainsAnalyzeView =
                decode_typed(raw, "analyze file_domains")?;
            (v.generation.clone(), AnalyzePayload::FileDomains(v))
        }
        AnalyzeMode::Cochange => {
            let v: acdd_core::ports::code_client::analyze::CochangeAnalyzeView =
                decode_typed(raw, "analyze cochange")?;
            (v.generation.clone(), AnalyzePayload::Cochange(v))
        }
        AnalyzeMode::Summary => {
            let v: acdd_core::ports::code_client::analyze::SummaryAnalyzeView =
                decode_typed(raw, "analyze summary")?;
            (v.generation.clone(), AnalyzePayload::Summary(v))
        }
        AnalyzeMode::DiffImpact => {
            let v: acdd_core::ports::code_client::analyze::DiffImpactAnalyzeView =
                decode_typed(raw, "analyze diff_impact")?;
            (v.generation.clone(), AnalyzePayload::DiffImpact(v))
        }
        AnalyzeMode::Path => {
            let v: acdd_core::ports::code_client::analyze::PathAnalyzeView =
                decode_typed(raw, "analyze path")?;
            (v.generation.clone(), AnalyzePayload::Path(v))
        }
        AnalyzeMode::WorktreeDiff | AnalyzeMode::Score => unreachable!("handled above"),
    };
    Ok(CodeResponse::AnalyzeDetail(AnalyzeResultView {
        generation,
        payload,
    }))
}

pub(super) fn handle_score(
    root: &Path,
    db: &Path,
    target: &str,
    include_suggestions: bool,
    limit: Option<usize>,
) -> Result<CodeResponse, AcddError> {
    let reader = open_reader(db, root)?;
    let page = paged_with_gen(limit, None, None)?;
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
        let raw = score_suggest::suggest_rules(&card).map_err(storage_err)?;
        decode_typed(raw, "score suggestions")?
    } else {
        Vec::new()
    };
    let scorecard: ScorecardView = decode_typed(&card, "scorecard")?;
    Ok(CodeResponse::Score(ScoreResultView {
        scorecard,
        suggestions,
    }))
}
