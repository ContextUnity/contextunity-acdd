//! Component rows and diagnostics shared by manifest discovery and its ecosystem parsers.

use std::{
    collections::{btree_map::Entry, BTreeMap},
    path::PathBuf,
};

use anyhow::{Context, Result};
use serde_json::{json, Value};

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

impl Component {
    pub(super) fn into_value(self) -> Value {
        let mut row = serde_json::Map::new();
        row.insert("workspace".into(), Value::String(self.workspace));
        row.insert("name".into(), self.name.map_or(Value::Null, Value::String));
        row.insert("ecosystem".into(), Value::String(self.ecosystem));
        row.insert("unit".into(), Value::String(self.unit));
        row.insert("root".into(), Value::String(self.root));
        row.insert("manifest_path".into(), Value::String(self.manifest_path));
        if let Some(description) = self.description {
            row.insert("description".into(), Value::String(description));
        }
        if let Some(workspace_members) = self.workspace_members {
            row.insert("workspace_members".into(), json!(workspace_members));
        }
        Value::Object(row)
    }
}

pub(super) fn add_diagnostic(
    diagnostics: &mut Vec<Value>,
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
        diagnostics.push(json!({
            "workspace": location.workspace,
            "manifest_path": location.manifest_path,
            "code": code,
            "reason": reason,
        }));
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
