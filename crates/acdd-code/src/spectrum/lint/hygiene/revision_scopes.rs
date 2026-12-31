//! Per-scope integrity facts of both revisions of the changed files, extracted by the pipeline live indexing uses.

use super::baseline_source::BaselineSource;
use crate::ast::fingerprints::CallSite;
use crate::ast::visitor::integrity_facts::{Suppression, TestFacts};
use crate::models::{Node, NodeDetailKey};
use crate::spectrum::lint::syntax::{
    credit_moves, is_callable, moved_key, Identity, MovedKey, MovedOrigin,
};
use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

/// Facts of one scope (callable, class, or module) at one revision.
#[derive(Default)]
pub(crate) struct RevisionScope {
    pub(crate) id: String,
    pub(crate) name: String,
    pub(crate) line: usize,
    pub(crate) is_test: bool,
    pub(crate) is_public: bool,
    pub(crate) callable: bool,
    pub(crate) tests: TestFacts,
    pub(crate) suppressions: Vec<Suppression>,
    /// Names the scope calls.
    pub(crate) callees: BTreeSet<String>,
    /// Parameters of a callable declaration.
    pub(crate) params: Vec<String>,
    /// Cognitive complexity of a callable declaration.
    pub(crate) cognitive_complexity: usize,
    /// The declaration as written.
    pub(crate) signature: Option<String>,
    /// Normalized statement hashes of the body, when it has statements.
    pub(crate) body: Option<Vec<u64>>,
}

type Scopes = BTreeMap<Identity, RevisionScope>;

/// Both revisions of the changed files, with the baseline scopes that moved credited to their destinations.
pub(crate) struct Revisions {
    pub(crate) baseline: Scopes,
    pub(crate) current: Scopes,
    /// Current scope -> baseline identity it moved from.
    pub(crate) moved: BTreeMap<Identity, Identity>,
}

impl Revisions {
    /// The scopes of `paths` at the baseline and in `current`; `None` when the baseline revision is unavailable.
    pub(crate) fn load(
        baseline: &BaselineSource<'_>,
        paths: &[&str],
        current: impl Fn(&str) -> Result<Option<String>, ()>,
    ) -> Option<Self> {
        // Only changes of the selected paths (or deletions) take part: an edit the diff did not select stays out.
        let mut changed = baseline.changed_origins();
        changed.retain(|(old, new)| {
            let now = new.as_deref().unwrap_or(old);
            paths.contains(&now) || matches!(current(now), Ok(None))
        });
        let renamed_from: BTreeMap<String, String> = changed
            .iter()
            .filter_map(|(old, new)| Some((new.clone()?, old.clone())))
            .collect();
        let mut base_paths: BTreeSet<&str> = changed.iter().map(|(old, _)| old.as_str()).collect();
        base_paths.extend(
            paths
                .iter()
                .map(|p| renamed_from.get(*p).map_or(*p, String::as_str)),
        );
        let renamed_to: BTreeMap<&str, &str> = renamed_from
            .iter()
            .map(|(new, old)| (old.as_str(), new.as_str()))
            .collect();
        let (mut base, mut curr) = (Scopes::new(), Scopes::new());
        // Paths whose revision does not parse: neither side of them takes part, so extraction failure is never absence.
        let mut unparsed: BTreeSet<String> = BTreeSet::new();
        let mut identical_renames: BTreeSet<String> = BTreeSet::new();
        let base_paths: Vec<&str> = base_paths.into_iter().collect();
        let mut read_paths: BTreeSet<String> = BTreeSet::new();
        let available = baseline.read(&base_paths, |path, src| {
            read_paths.insert(path.to_owned());
            if let (Some(base_src), Some(&new_path)) = (src, renamed_to.get(path)) {
                if let Ok(Some(curr_src)) = current(new_path) {
                    if base_src == curr_src {
                        identical_renames.insert(new_path.to_owned());
                        return;
                    }
                }
            }
            match src.map(|src| scopes_of(path, src)) {
                Some(Some(scopes)) => base.extend(scopes),
                Some(None) => drop(unparsed.insert(path.to_owned())),
                None => {}
            }
        });
        // A baseline blob Git could not read is unknown, never absent: neither revision of it takes part.
        let unread = base_paths.iter().filter(|p| !read_paths.contains(**p));
        unparsed.extend(unread.map(|p| (*p).to_owned()));
        for &path in paths {
            if identical_renames.contains(path) {
                continue;
            }
            match current(path).map(|src| src.map(|src| scopes_of(path, &src))) {
                Ok(Some(Some(scopes))) => curr.extend(scopes),
                Ok(Some(None)) | Err(()) => drop(unparsed.insert(path.to_owned())),
                Ok(None) => {}
            }
        }
        let linked = renamed_from
            .iter()
            .filter(|(new, old)| unparsed.contains(*new) != unparsed.contains(*old));
        let linked: Vec<String> = linked.flat_map(|(n, o)| [n.clone(), o.clone()]).collect();
        unparsed.extend(linked);
        base.retain(|id, _| !unparsed.contains(&id.0));
        curr.retain(|id, _| !unparsed.contains(&id.0));
        let moved = moved_scopes(&base, &curr, &renamed_from);
        available.then_some(Self {
            baseline: base,
            current: curr,
            moved,
        })
    }

    /// The baseline scope `identity` continues: its own, or the scope it moved from.
    pub(crate) fn origin(&self, identity: &Identity) -> Option<&RevisionScope> {
        let at = self.moved.get(identity).unwrap_or(identity);
        self.baseline.get(at)
    }

    /// Production callables whose declaration or body differs between the revisions (a pure move is no change).
    pub(crate) fn changed_production(&self) -> BTreeSet<&Identity> {
        let moved_from: BTreeSet<&Identity> = self.moved.values().collect();
        let now = self
            .current
            .iter()
            .map(|(id, is)| (id, self.origin(id), Some(is)));
        let gone = (self.baseline.iter())
            .filter(|(id, _)| !self.current.contains_key(*id) && !moved_from.contains(id))
            .map(|(id, was)| (id, Some(was), None));
        let scopes = now.chain(gone);
        let changed = scopes.filter(|(_, was, is)| {
            let scope = is.or(*was).filter(|s| s.callable && !s.is_test);
            scope.is_some() && was.map(RevisionScope::shape) != is.map(RevisionScope::shape)
        });
        changed.map(|(id, ..)| id).collect()
    }
}

impl RevisionScope {
    /// The declaration and body facts a production change shows in.
    fn shape(&self) -> (Option<&str>, Option<&[u64]>) {
        (self.signature.as_deref(), self.body.as_deref())
    }
}

/// How a scope is recognized after a move: by its local name, or by the facts it carries.
type MoveKey = dyn Fn(&Identity, &RevisionScope) -> MovedKey;

fn by_name((path, qualname): &Identity, _: &RevisionScope) -> MovedKey {
    let module = crate::languages::module_name(path);
    let (lang, local) = moved_key(path, qualname);
    (
        lang,
        if *qualname == module {
            String::new()
        } else {
            local
        },
    )
}

fn by_facts((path, _): &Identity, scope: &RevisionScope) -> MovedKey {
    let lang = crate::languages::for_path(Path::new(path)).map_or("", |l| l.id());
    let marks: Vec<_> = scope
        .suppressions
        .iter()
        .map(|s| (&s.marker, s.reason))
        .collect();
    let t = &scope.tests;
    let candidate_callees: Vec<&str> = t.candidates.iter().map(|c| c.callee.as_str()).collect();
    let tests = (
        t.strict,
        t.other,
        t.presence,
        t.skips,
        &t.literals,
        t.sleep_lines.len(),
        candidate_callees,
    );
    let facts = (scope.callable, scope.is_test, tests, marks, &scope.body);
    (lang, format!("{facts:?}"))
}

/// Baseline scopes absent from the current revision credited to the unique current scope they moved to: by Git rename
/// edge or local name first, then a same-fact rename within a file.
fn moved_scopes(
    base: &Scopes,
    curr: &Scopes,
    renamed_from: &BTreeMap<String, String>,
) -> BTreeMap<Identity, Identity> {
    let mut origins: Vec<&Identity> = base.keys().filter(|id| !curr.contains_key(*id)).collect();
    let mut destinations: Vec<&Identity> =
        curr.keys().filter(|id| !base.contains_key(*id)).collect();
    let (mut moved, no_renames) = (BTreeMap::new(), BTreeMap::new());
    let by_name = &|id: &Identity, s: &RevisionScope| by_name(id, s);
    let by_facts = &|id: &Identity, s: &RevisionScope| by_facts(id, s);
    let passes: [(&MoveKey, &BTreeMap<String, String>); 2] =
        [(by_name, renamed_from), (by_facts, &no_renames)];
    for (key_of, renames) in passes {
        let rows = origins.iter().enumerate().map(|(i, id)| MovedOrigin {
            identity: (*id).clone(),
            name: base[*id].name.clone(),
            key: key_of(id, &base[*id]),
            score: Some(i),
            public: false,
        });
        let dests = destinations
            .iter()
            .map(|id| ((*id).clone(), key_of(id, &curr[*id])));
        let credits = credit_moves(rows.collect(), dests.collect(), renames);
        let used: BTreeSet<usize> = credits.values().copied().collect();
        moved.extend(
            credits
                .iter()
                .map(|(dest, i)| (dest.clone(), origins[*i].clone())),
        );
        let kept = origins
            .iter()
            .enumerate()
            .filter(|(i, _)| !used.contains(i));
        origins = kept.map(|(_, id)| *id).collect();
        destinations.retain(|id| !credits.contains_key(*id));
    }
    moved
}

/// The scopes of `source`, keyed by `(path, qualname)`; `None` when the file does not parse cleanly.
fn scopes_of(path: &str, source: &str) -> Option<Scopes> {
    let language = crate::languages::for_path(Path::new(path))?;
    let ext = crate::ast::default_extractor();
    let typed = ext.extract_typed(path, language.id(), source).ok()?; // allow-discard: unparseable revision yields None
    let facts = typed.facts;
    if !facts.errors.is_empty() {
        return None;
    }
    let bodies: BTreeMap<&str, Vec<u64>> = facts
        .statement_fingerprints
        .iter()
        .map(|f| {
            (
                f.node_id.as_str(),
                f.statements.iter().map(|s| s.hash).collect(),
            )
        })
        .collect();
    Some(
        facts
            .nodes
            .iter()
            .map(|node| {
                let scope = scope_of(node, bodies.get(node.id.as_str()).cloned());
                ((path.to_owned(), node.qualname.clone()), scope)
            })
            .collect(),
    )
}

fn scope_of(node: &Node, body: Option<Vec<u64>>) -> RevisionScope {
    let sites: Vec<CallSite> = detail(node, NodeDetailKey::CALL_SITES);
    RevisionScope {
        id: node.id.clone(),
        name: node.name.clone(),
        line: node.line,
        is_test: node.is_test,
        is_public: crate::models::NodeDetailFlags::from_value(&node.details).is_public,
        callable: is_callable(node.kind),
        tests: detail(node, NodeDetailKey::TEST_FACTS),
        suppressions: detail(node, NodeDetailKey::SUPPRESSIONS),
        callees: sites.into_iter().map(|site| site.callee).collect(),
        params: detail(node, NodeDetailKey::PARAMS),
        cognitive_complexity: detail(node, "cognitive_complexity"),
        signature: node.detail_str(NodeDetailKey::SIGNATURE).map(str::to_owned),
        body,
    }
}

/// The persisted fact `key` of `node`; its default when absent.
fn detail<T: serde::de::DeserializeOwned + Default>(node: &Node, key: &str) -> T {
    let value = node.details.get(key).cloned();
    value
        .and_then(|v| serde_json::from_value(v).ok())
        .unwrap_or_default()
}
