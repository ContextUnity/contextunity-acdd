//! Component rows and diagnostics shared by manifest discovery and its ecosystem parsers.

use std::{
    collections::{btree_map::Entry, BTreeMap},
    path::PathBuf,
};

use acdd_core::ports::code_client::discovery::ManifestDiagnosticView;
use anyhow::{Context, Result};

pub(super) struct ManifestLocation {
    pub(super) workspace: String,
    pub(super) base: PathBuf,
    pub(super) relative_path: PathBuf,
    pub(super) root: String,
    pub(super) manifest_path: String,
}

pub(super) struct Component {
    pub(super) workspace: String,
    pub(super) name: Option<String>,
    pub(super) ecosystem: String,
    pub(super) unit: String,
    pub(super) root: String,
    pub(super) manifest_path: String,
    pub(super) description: Option<String>,
    pub(super) workspace_members: Option<Vec<String>>,
}

pub(super) fn add_diagnostic(
    diagnostics: &mut Vec<ManifestDiagnosticView>,
    total: &mut usize,
    limit: usize,
    location: &ManifestLocation,
    code: &str,
    reason: &str,
) -> Result<()> {
    *total = total
        .checked_add(1)
        .context("manifest diagnostic count overflow")?;
    if diagnostics.len() < limit {
        diagnostics.push(ManifestDiagnosticView {
            workspace: location.workspace.clone(),
            manifest_path: location.manifest_path.clone(),
            code: code.to_owned(),
            reason: reason.to_owned(),
        });
    }
    Ok(())
}

pub(super) fn insert_component(
    components: &mut BTreeMap<(String, String, String), Component>,
    next: Component,
) {
    let key = (
        next.workspace.clone(),
        next.root.clone(),
        next.ecosystem.clone(),
    );
    match components.entry(key) {
        Entry::Vacant(entry) => {
            entry.insert(next);
        }
        Entry::Occupied(mut entry) => entry.get_mut().merge(next),
    }
}

impl Component {
    /// Folds a later manifest of the same component root into this row.
    fn merge(&mut self, mut next: Component) {
        if self.name.is_none() && next.name.is_some() {
            let workspace_members = self.workspace_members.take();
            *self = next;
            if let Some(members) = workspace_members {
                append_workspace_members(&mut self.workspace_members, members);
            }
            return;
        }
        if self.description.is_none() {
            self.description = next.description.take();
        }
        if self.workspace_members.is_none() && next.workspace_members.is_some() {
            self.workspace_members = next.workspace_members.take();
        } else if let Some(members) = next.workspace_members.take() {
            append_workspace_members(&mut self.workspace_members, members);
        }
    }
}

fn append_workspace_members(target: &mut Option<Vec<String>>, members: Vec<String>) {
    let target = target.get_or_insert_with(Vec::new);
    for member in members {
        if !target.contains(&member) {
            target.push(member);
        }
    }
}
