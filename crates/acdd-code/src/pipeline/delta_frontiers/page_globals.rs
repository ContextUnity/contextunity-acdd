//! Page and stylesheet-bundle global frontier: a classic script or stylesheet reads declarations of
//! every file linked to it, so the whole linked group relinks together.

use super::admission::{load_frontier_local_facts, DeltaAdmission};
use crate::linker::html::scripts::{linked_files, shares_globals};
use crate::models::FileEntry;
use crate::semantic::typed_facts::TypedFacts;
use crate::store::writer::frontier_batch::FrontierDependencyQuery;
use anyhow::Result;
use std::collections::{BTreeMap, BTreeSet};

struct LinkedGroup<'a> {
    inventory: &'a BTreeMap<&'a str, &'a FileEntry>,
    previous: &'a BTreeMap<&'a str, &'a FileEntry>,
    members: BTreeSet<String>,
}

impl LinkedGroup<'_> {
    fn language(&self, path: &str) -> Option<&str> {
        self.inventory
            .get(path)
            .or_else(|| self.previous.get(path))
            .map(|file| file.language.as_str())
    }

    fn is_linking(&self, path: &str) -> bool {
        self.language(path).is_some_and(shares_globals)
    }

    /// Records the links `path` had in any of `versions` and returns their targets.
    fn follow(&mut self, path: &str, versions: [&BTreeMap<String, TypedFacts>; 3]) -> Vec<String> {
        let Some(language) = self.language(path) else {
            return Vec::new();
        };
        let targets: Vec<String> = versions
            .iter()
            .filter_map(|version| version.get(path))
            .flat_map(|typed| linked_files(path, language, typed))
            .filter(|target| self.language(target).is_some())
            .collect();
        if !targets.is_empty() {
            self.members.insert(path.to_owned());
            self.members.extend(targets.iter().cloned());
        }
        targets
    }
}

/// Adds every page, classic script and stylesheet linked, before or after the change, to an
/// affected file.
pub(super) fn expand_page_global_groups(
    admission: &DeltaAdmission,
    inventory: &BTreeMap<&str, &FileEntry>,
    previous: &BTreeMap<&str, &FileEntry>,
    facts: &mut BTreeMap<String, TypedFacts>,
    old_modified_facts: &BTreeMap<String, TypedFacts>,
    affected: &mut BTreeSet<String>,
) -> Result<()> {
    let mut group = LinkedGroup {
        inventory,
        previous,
        members: BTreeSet::new(),
    };
    let deleted = admission
        .modified
        .iter()
        .filter(|path| !inventory.contains_key(path.as_str()) && group.is_linking(path));
    let old_deleted: BTreeMap<_, _> =
        load_frontier_local_facts(&admission.admitted, deleted.map(String::as_str))?
            .into_iter()
            .collect();
    let mut visited = affected.clone();
    let mut wave = affected.clone();
    while !wave.is_empty() {
        let missing = wave.iter().map(String::as_str).filter(|path| {
            group.is_linking(path) && inventory.contains_key(path) && !facts.contains_key(*path)
        });
        let loaded = load_frontier_local_facts(&admission.admitted, missing)?;
        facts.extend(loaded);
        let mut next = BTreeSet::new();
        for (owner, upstream) in admission
            .admitted
            .load_frontier_dependency_pairs(FrontierDependencyQuery::ImportingOwners, &wave)?
        {
            if group.is_linking(&owner) {
                group.members.insert(upstream);
                group.members.insert(owner.clone());
                next.insert(owner);
            }
        }
        for path in &wave {
            next.extend(group.follow(path, [facts, old_modified_facts, &old_deleted]));
        }
        next.retain(|path| visited.insert(path.clone()));
        wave = next;
    }
    affected.extend(
        group
            .members
            .into_iter()
            .filter(|path| inventory.contains_key(path.as_str())),
    );
    Ok(())
}
