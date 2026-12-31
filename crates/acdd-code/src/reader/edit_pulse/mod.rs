//! Read-only post-edit advisory evaluator (`evaluate_edit_pulse`).

mod docs;
mod ratchets;
mod rules;
mod signatures;
pub mod types;

pub use crate::models::tags::RatchetKind;
pub use types::EditPulseRequest;

use crate::lint_contract::{ArchitectureConfig, BuiltinRuleId, RuleOption};
use crate::models::details::NodeDetailFlags;
use crate::semantic::typed_facts::TypedFacts;
use crate::spectrum::lint::hygiene::baseline_source::BaselineSource;
use crate::spectrum::lint::syntax::{
    changed_baseline_callables, cognitive_score, is_callable, MovedOrigin,
};
use crate::spectrum::traversal::duplicates::{
    callable_baseline_set, collect_symbol_duplicates_with_live, DuplicateScanRequest,
    LiveDuplicateFile,
};
use crate::store::test_scope::{compute_test_scope, node_test_spans};
use acdd_core::file_roles::{is_test_line, FileRoleClassifier};
use acdd_core::path_policy::normalize_rel_path;
use anyhow::Result;
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use types::{
    severity_priority, EditPulseFinding, EditPulseReport, LiveCodeFile, LiveDocFile,
    MAX_PULSE_LINES, PRIORITY_CLONE, PRIORITY_REUSE_HINT, PRIORITY_WARN_RULE,
};

/// Live `syntax.parse` / `syntax.parse_gap` finding at the resolved severity priority (`None` priority = rule disabled).
fn parse_finding(
    priority: Option<u8>,
    kind: &'static str,
    rel: &str,
    line: usize,
    message: String,
) -> Option<EditPulseFinding> {
    priority.map(|p| EditPulseFinding::new(p, kind, rel.to_owned(), line, message))
}

/// Clone and reuse-hint advisories for the live files, honoring the resolved `duplicates.*` enablement and severity.
fn push_duplicate_advisories(
    conn: Option<&Connection>,
    live_code: &[LiveCodeFile],
    suppressed_paths: &HashSet<String>,
    arch: &ArchitectureConfig,
    findings: &mut Vec<EditPulseFinding>,
) {
    let dirty_paths: Vec<String> = live_code.iter().map(|f| f.path.clone()).collect();
    let dirty_set: HashSet<&str> = dirty_paths.iter().map(String::as_str).collect();
    let live_overlays: Vec<LiveDuplicateFile<'_>> = live_code
        .iter()
        .map(|f| LiveDuplicateFile {
            path: &f.path,
            typed: &f.typed,
            unchanged_callables: f.unchanged_callables.as_ref(),
        })
        .collect();
    let scan = DuplicateScanRequest {
        scope: "",
        probe_paths: Some(&dirty_paths),
        thresholds: crate::spectrum::lint::duplicates::duplicate_thresholds(arch),
        tests_only: false,
        registry: None,
    };
    let suppressed_refs: HashSet<&str> = suppressed_paths.iter().map(String::as_str).collect();
    let Ok(dups) = collect_symbol_duplicates_with_live(
        conn.map(|c| c as &dyn crate::store::lattice::LatticeView),
        &scan,
        &live_overlays,
        &suppressed_refs,
    ) else {
        return;
    };
    let clone_groups = dups.groups.iter().filter_map(|group| {
        let rule = arch
            .settings
            .rule(crate::spectrum::lint::duplicates::match_rule_id(
                group.match_type,
            ));
        let priority = severity_priority(rule.severity(), PRIORITY_CLONE);
        rule.enabled().then_some((group, priority))
    });
    for (group, priority) in clone_groups.take(MAX_PULSE_LINES) {
        let loc = group
            .locations
            .iter()
            .find(|l| dirty_set.contains(dups.candidates[l.candidate_idx].path.as_str()))
            .or_else(|| group.locations.first());
        if let Some(loc) = loc {
            let cand = &dups.candidates[loc.candidate_idx];
            findings.push(EditPulseFinding::new(
                priority,
                "clone",
                cand.path.clone(),
                loc.line,
                format!(
                    "{} duplicate `{}` ({} lines across {} locations)",
                    group.match_type.as_str(),
                    cand.name,
                    group.line_count,
                    group.locations.len()
                ),
            ));
        }
    }
    let reuse = arch.settings.rule(BuiltinRuleId::DuplicatesReuseHint);
    let hint_limit = if reuse.enabled() { 2 } else { 0 };
    for hint in dups.reuse_hints.iter().take(hint_limit) {
        findings.push(EditPulseFinding::new(
            severity_priority(reuse.severity(), PRIORITY_REUSE_HINT),
            "reuse_hint",
            hint.probe_path.clone(),
            hint.probe_line,
            format!(
                "reuse candidate `{}` in {}:{} ({} callers)",
                hint.owner_name, hint.owner_path, hint.owner_line, hint.inbound_callers
            ),
        ));
    }
}

impl EditPulseReport {
    fn admit_live_files(
        &mut self,
        request: &EditPulseRequest<'_>,
        canonical_root: &Path,
        roles: &FileRoleClassifier,
    ) -> (Vec<(String, String)>, HashSet<String>) {
        let mut seen_paths = HashSet::new();
        let mut suppressed_paths = HashSet::new();
        let mut admitted_files: Vec<(String, String)> = Vec::new();
        let mut ignores = crate::scanner::IgnoreCache::default();
        for raw in request.paths {
            let Some(rel) = normalize_rel_path(raw) else {
                self.skipped_paths.push(raw.clone());
                continue;
            };
            if !seen_paths.insert(rel.clone()) {
                continue;
            }
            if !request.policy.is_candidate_included(&rel)
                || roles.classify(&rel).is_archive()
                || crate::scanner::is_rel_path_ignored(
                    canonical_root,
                    &rel,
                    request.adapter,
                    &mut ignores,
                )
            {
                self.skipped_paths.push(rel);
                continue;
            }
            match acdd_core::fs::confined_io::read_confined_regular_utf8(
                canonical_root,
                Path::new(&rel),
            ) {
                Ok(source) => {
                    self.checked_paths.push(rel.clone());
                    admitted_files.push((rel, source));
                }
                Err(err) => {
                    if err.kind() == std::io::ErrorKind::NotFound
                        && acdd_core::fs::confined_io::checked_child(
                            canonical_root,
                            Path::new(&rel),
                        )
                        .is_ok()
                    {
                        suppressed_paths.insert(rel.clone());
                    }
                    self.skipped_paths.push(rel);
                }
            }
        }
        (admitted_files, suppressed_paths)
    }
}

type ExtractedLiveFiles = (Vec<LiveCodeFile>, Vec<Option<TypedFacts>>, Vec<LiveDocFile>);

fn extract_live_files(
    admitted_files: Vec<(String, String)>,
    baselines: &HashMap<String, Option<String>>,
    roles: &FileRoleClassifier,
    known_zones: &std::collections::BTreeSet<String>,
    parse_priorities: (Option<u8>, Option<u8>),
    findings: &mut Vec<EditPulseFinding>,
) -> Result<ExtractedLiveFiles> {
    let mut live_code: Vec<LiveCodeFile> = Vec::new();
    let mut base_typed_by_idx: Vec<Option<TypedFacts>> = Vec::new();
    let mut live_docs: Vec<LiveDocFile> = Vec::new();

    for (rel, source) in admitted_files {
        if baselines
            .get(&rel)
            .is_some_and(|base| base.as_ref() == Some(&source))
        {
            continue;
        }
        if rel.ends_with(".md") || rel.ends_with(".mdx") {
            let sections = crate::docs::extract_with_details_with_zones(
                &rel,
                &source,
                0.0,
                &[],
                Some(known_zones),
            )?;
            let anchors = sections
                .iter()
                .map(|(sec, _)| crate::docs::markdown_slug(&sec.section_title))
                .filter(|slug| !slug.is_empty())
                .collect();
            live_docs.push(LiveDocFile {
                path: rel,
                sections,
                anchors,
            });
            continue;
        }
        let Some(profile) = crate::languages::for_path(Path::new(&rel)) else {
            continue;
        };
        let lang = profile.id();
        let (eff_priority, finding_kind) = if profile.grammar_fidelity().is_best_effort() {
            (parse_priorities.1, "parse_gap")
        } else {
            (parse_priorities.0, "syntax")
        };
        let typed =
            match crate::ast::extract_typed_with_role(&rel, lang, &source, roles.classify(&rel)) {
                Ok(typed) => {
                    findings.extend(typed.facts.errors.iter().filter_map(|err| {
                        parse_finding(
                            eff_priority,
                            finding_kind,
                            &rel,
                            err.line,
                            err.message.clone(),
                        )
                    }));
                    typed
                }
                Err(err) => {
                    let message = format!("parse error while extracting live AST: {err}");
                    findings.extend(parse_finding(eff_priority, finding_kind, &rel, 1, message));
                    continue;
                }
            };
        let (file_is_test, test_spans) = compute_test_scope(&typed);
        let file_is_test = file_is_test || roles.classify(&rel).is_test();
        let base_typed = baselines
            .get(&rel)
            .and_then(Option::as_ref)
            .and_then(|base_src| {
                // allow-discard: skip unparseable baseline file
                crate::ast::extract_typed_with_role(&rel, lang, base_src, roles.classify(&rel)).ok()
            });
        let unchanged_callables = base_typed.as_ref().map(callable_baseline_set);
        base_typed_by_idx.push(base_typed);
        live_code.push(LiveCodeFile {
            path: rel,
            lang,
            source,
            typed,
            file_is_test,
            test_spans,
            unchanged_callables,
        });
    }
    Ok((live_code, base_typed_by_idx, live_docs))
}

type BaselineMap = HashMap<String, Option<String>>;
type ChangedOrigins = Vec<(String, Option<String>)>;

/// Loads direct baseline blobs for `admitted_files` in one `git cat-file --batch` call and
/// queries `git diff --name-status` only when a live file is absent at `rev` (rename origin check).
fn load_live_baselines(
    canonical_root: &Path,
    rev: &str,
    admitted_files: &[(String, String)],
) -> (Option<BaselineMap>, Option<ChangedOrigins>) {
    let source = BaselineSource::Git(canonical_root, Some(rev));
    let direct_paths: Vec<&str> = admitted_files.iter().map(|(p, _)| p.as_str()).collect();
    let mut sources: HashMap<String, Option<String>> = HashMap::new();
    let available = source.read(&direct_paths, |path, src| {
        sources.insert(path.to_owned(), src.map(str::to_owned));
    });
    if !available {
        return (None, None);
    }
    let missing_live: Vec<&str> = admitted_files
        .iter()
        .filter(|(p, _)| sources.get(p.as_str()).is_some_and(Option::is_none))
        .map(|(p, _)| p.as_str())
        .collect();
    if missing_live.is_empty() {
        return (Some(sources), None);
    }
    let changed = source.changed_origins();
    let renamed_from: HashMap<&str, &str> = changed
        .iter()
        .filter_map(|(origin, renamed_to)| Some((renamed_to.as_deref()?, origin.as_str())))
        .collect();
    let rename_origins: Vec<(&str, &str)> = missing_live
        .iter()
        .filter_map(|&live_path| {
            renamed_from
                .get(live_path)
                .copied()
                .map(|origin| (live_path, origin))
        })
        .collect();
    if !rename_origins.is_empty() {
        let origin_paths: Vec<&str> = rename_origins.iter().map(|&(_, origin)| origin).collect();
        let mut origin_sources: HashMap<String, Option<String>> = HashMap::new();
        if source.read(&origin_paths, |path, src| {
            origin_sources.insert(path.to_owned(), src.map(str::to_owned));
        }) {
            for (live_path, origin) in rename_origins {
                if let Some(src) = origin_sources.get(origin) {
                    sources.insert(live_path.to_owned(), src.clone());
                }
            }
        }
    }
    (Some(sources), Some(changed))
}

/// Returns `true` when any non-test production file introduces a callable absent at its baseline
/// identity that could receive move credit from deleted baseline files (public or over complexity).
fn has_new_ratchet_candidate(
    arch: &ArchitectureConfig,
    live_code: &[LiveCodeFile],
    base_typed: &[Option<TypedFacts>],
    baselines: Option<&HashMap<String, Option<String>>>,
) -> bool {
    let Some(baselines) = baselines else {
        return false;
    };
    let cc = arch
        .settings
        .rule(BuiltinRuleId::SyntaxCognitiveComplexityExceeded);
    let cc_enabled = cc.enabled();
    let cc_limit = cc.limit(RuleOption::MaxCognitiveComplexity);
    for (live, base) in live_code.iter().zip(base_typed) {
        if live.file_is_test {
            continue;
        }
        let base_facts = match (baselines.get(&live.path), base) {
            (Some(None), _) => None,
            (Some(Some(_)), Some(b)) => Some(b),
            _ => continue,
        };
        let base_spans = base_facts.map_or_else(Vec::new, |b| node_test_spans(&b.facts.nodes));
        let base_qualnames: HashSet<&str> = base_facts
            .into_iter()
            .flat_map(|b| b.facts.nodes.iter())
            .filter(|n| {
                is_callable(n.kind)
                    && !n.is_test
                    && !n.generated
                    && !is_test_line(&base_spans, false, n.line)
            })
            .map(|n| n.qualname.as_str())
            .collect();
        for node in &live.typed.facts.nodes {
            if !is_callable(node.kind)
                || node.is_test
                || node.generated
                || is_test_line(&live.test_spans, false, node.line)
                || base_qualnames.contains(node.qualname.as_str())
            {
                continue;
            }
            let is_public = NodeDetailFlags::from_value(&node.details).is_public;
            let over_cc = cc_enabled && cognitive_score(&node.details).unwrap_or(0) > cc_limit;
            if is_public || over_cc {
                return true;
            }
        }
    }
    false
}

/// Loads deleted-file baseline callables lazily for A/D split-move credit.
fn load_deleted_origins(
    canonical_root: &Path,
    rev: &str,
    cached_changed: Option<Vec<(String, Option<String>)>>,
    roles: &FileRoleClassifier,
) -> Vec<MovedOrigin> {
    let source = BaselineSource::Git(canonical_root, Some(rev));
    let changed = cached_changed.unwrap_or_else(|| source.changed_origins());
    let deleted = changed
        .into_iter()
        .filter(|(origin, to)| to.is_none() && !canonical_root.join(origin).exists());
    changed_baseline_callables(&source, deleted, |p| roles.classify(p)).1
}

/// Evaluates confined live files strictly in RAM + optional read-only SQLite snapshot `conn`; the
/// facade's `evaluate_edit_pulse` admits that snapshot.
pub(crate) fn evaluate(
    conn: Option<&Connection>,
    request: &EditPulseRequest<'_>,
) -> Result<EditPulseReport> {
    let canonical_root = acdd_core::fs::canonicalize_path(request.workspace_root)?;
    let mut report = EditPulseReport::default();
    let roles = request
        .adapter
        .map_or_else(FileRoleClassifier::default, |adapter| {
            crate::pipeline::effective_file_role_classifier(&canonical_root, adapter)
        });
    let (admitted_files, suppressed_paths) =
        report.admit_live_files(request, &canonical_root, &roles);
    if admitted_files.is_empty() {
        return Ok(report);
    }

    // Per readable path: `Some(source)` at the baseline (a Git-renamed file's from its origin path), `None` absent there;
    // `None` without a requested or available baseline revision, so ratchets never treat existing files as new.
    let (baselines, cached_changed) = match request.git_baseline {
        Some(rev) => load_live_baselines(&canonical_root, rev, &admitted_files),
        None => (None, None),
    };

    let (arch_cfg, loaded_rules) = rules::resolve_live_rules(
        conn.map(|c| c as &dyn crate::store::lattice::LintLattice),
        request.architecture,
    )?;
    let known_zones = arch_cfg.zone_names();
    let parse = arch_cfg.settings.rule(BuiltinRuleId::SyntaxParse);
    let parse_priority = parse
        .enabled()
        .then(|| severity_priority(parse.severity(), PRIORITY_WARN_RULE));
    let parse_gap = arch_cfg.settings.rule(BuiltinRuleId::SyntaxParseGap);
    let parse_gap_priority = parse_gap
        .enabled()
        .then(|| severity_priority(parse_gap.severity(), PRIORITY_WARN_RULE));
    let (live_code, base_typed_by_idx, live_docs) = extract_live_files(
        admitted_files,
        baselines.as_ref().unwrap_or(&HashMap::new()),
        &roles,
        &known_zones,
        (parse_priority, parse_gap_priority),
        &mut report.findings,
    )?;

    if !live_code.is_empty() {
        // Callables of deleted baseline files: loaded lazily only when a live production callable
        // absent at baseline could receive A/D split-move credit.
        let deleted_origins = match request.git_baseline {
            Some(rev)
                if has_new_ratchet_candidate(
                    &arch_cfg,
                    &live_code,
                    &base_typed_by_idx,
                    baselines.as_ref(),
                ) =>
            {
                load_deleted_origins(&canonical_root, rev, cached_changed, &roles)
            }
            _ => Vec::new(),
        };
        let live = (&live_code[..], &base_typed_by_idx[..]);
        let (baselines, findings) = (baselines.as_ref(), &mut report.findings);
        ratchets::push_ratchet_findings(&arch_cfg, live, baselines, deleted_origins, findings);
        rules::evaluate_live_rules(
            &rules::LiveRuleContext {
                root: &canonical_root,
                conn: conn.map(|c| c as &dyn crate::store::lattice::LintLattice),
                arch: &arch_cfg,
                loaded_rules: &loaded_rules,
                live_code: &live_code,
                adapter: request.adapter,
                link_fn: request.link_fn,
            },
            &mut report.findings,
        )?;
        let sig_pairs: Vec<(&LiveCodeFile, &TypedFacts)> = live_code
            .iter()
            .zip(base_typed_by_idx.iter())
            .filter_map(|(live, base)| base.as_ref().map(|b| (live, b)))
            .collect();
        if !sig_pairs.is_empty() {
            signatures::evaluate_signature_changes(conn, &sig_pairs, &mut report.findings)?;
        }
        push_duplicate_advisories(
            conn,
            &live_code,
            &suppressed_paths,
            &arch_cfg,
            &mut report.findings,
        );
    }

    if !live_docs.is_empty() || (!live_code.is_empty() && conn.is_some()) {
        docs::evaluate_live_docs(
            &canonical_root,
            conn,
            &live_docs,
            &live_code,
            &suppressed_paths,
            &mut report.findings,
        )?;
    }

    report.findings.sort_by(|a, b| {
        (a.priority, &a.path, a.line, &a.kind, &a.message)
            .cmp(&(b.priority, &b.path, b.line, &b.kind, &b.message))
    });
    report.findings.dedup();
    report.lines = report
        .findings
        .iter()
        .take(MAX_PULSE_LINES)
        .map(|f| format!("[{}] {}:{} — {}", f.kind, f.path, f.line, f.message))
        .collect();
    Ok(report)
}
