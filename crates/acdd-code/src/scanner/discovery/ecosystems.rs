//! Ecosystem manifest parsers that turn one manifest into workspace components and diagnostics.

use std::collections::BTreeMap;

use acdd_core::ports::code_client::discovery::ManifestDiagnosticView;
use anyhow::Result;
use serde_json::Value;

use super::model::{add_diagnostic, insert_component, Component, ManifestLocation};

pub(super) fn parse_cargo(
    content: &str,
    location: &ManifestLocation,
    components: &mut BTreeMap<(String, String, String), Component>,
    diagnostics: &mut Vec<ManifestDiagnosticView>,
    diagnostic_total: &mut usize,
    diagnostic_limit: usize,
) -> Result<()> {
    let document = match toml::from_str::<toml::Value>(content) {
        Ok(document) => document,
        Err(_) => {
            add_diagnostic(
                diagnostics,
                diagnostic_total,
                diagnostic_limit,
                location,
                "malformed_manifest",
                "Cargo manifest is not valid TOML",
            )?;
            return Ok(());
        }
    };
    let workspace = document.get("workspace");
    if workspace.is_some() && workspace.is_some_and(|table| table.as_table().is_none()) {
        add_diagnostic(
            diagnostics,
            diagnostic_total,
            diagnostic_limit,
            location,
            "invalid_workspace_shape",
            "Cargo workspace declaration must be a table",
        )?;
    }
    let workspace_members = workspace
        .and_then(|table| table.get("members"))
        .and_then(|members| members.as_array())
        .map(|values| {
            let mut members = Vec::new();
            for value in values {
                if let Some(member) = value.as_str() {
                    members.push(member.to_owned());
                }
            }
            members
        });
    if workspace.is_some()
        && workspace
            .and_then(|table| table.get("members"))
            .is_some_and(|members| {
                members.as_array().is_none()
                    || members
                        .as_array()
                        .is_some_and(|values| values.iter().any(|value| value.as_str().is_none()))
            })
    {
        add_diagnostic(
            diagnostics,
            diagnostic_total,
            diagnostic_limit,
            location,
            "invalid_workspace_members",
            "Cargo workspace members must be an array of paths or patterns",
        )?;
    }

    let package = document.get("package");
    let name = package
        .and_then(|table| table.get("name"))
        .and_then(toml::Value::as_str)
        .filter(|name| !name.trim().is_empty());
    if package.is_some() && name.is_none() {
        add_diagnostic(
            diagnostics,
            diagnostic_total,
            diagnostic_limit,
            location,
            "missing_package_name",
            "Cargo package manifest does not declare a usable package name",
        )?;
    }
    let description = package
        .and_then(|table| table.get("description"))
        .and_then(toml::Value::as_str)
        .map(str::to_owned);
    if package
        .and_then(|table| table.get("description"))
        .is_some_and(|value| value.as_str().is_none())
    {
        add_diagnostic(
            diagnostics,
            diagnostic_total,
            diagnostic_limit,
            location,
            "invalid_description",
            "Cargo package description must be a string",
        )?;
    }

    if let Some(name) = name {
        insert_component(
            components,
            Component {
                workspace: location.workspace.clone(),
                name: Some(name.to_owned()),
                ecosystem: "rust".into(),
                unit: "package".into(),
                root: location.root.clone(),
                manifest_path: location.manifest_path.clone(),
                description,
                workspace_members,
            },
        );
    } else if workspace.is_some() {
        insert_component(
            components,
            Component {
                workspace: location.workspace.clone(),
                name: None,
                ecosystem: "rust".into(),
                unit: "workspace".into(),
                root: location.root.clone(),
                manifest_path: location.manifest_path.clone(),
                description: None,
                workspace_members,
            },
        );
    } else if package.is_none() {
        add_diagnostic(
            diagnostics,
            diagnostic_total,
            diagnostic_limit,
            location,
            "unsupported_manifest_shape",
            "Cargo manifest declares neither a package nor a workspace",
        )?;
    }
    Ok(())
}

pub(super) fn parse_python(
    content: &str,
    location: &ManifestLocation,
    components: &mut BTreeMap<(String, String, String), Component>,
    diagnostics: &mut Vec<ManifestDiagnosticView>,
    diagnostic_total: &mut usize,
    diagnostic_limit: usize,
) -> Result<()> {
    let document = match toml::from_str::<toml::Value>(content) {
        Ok(document) => document,
        Err(_) => {
            add_diagnostic(
                diagnostics,
                diagnostic_total,
                diagnostic_limit,
                location,
                "malformed_manifest",
                "Python project manifest is not valid TOML",
            )?;
            return Ok(());
        }
    };
    let project = document.get("project");
    let poetry = document.get("tool").and_then(|tool| tool.get("poetry"));
    if project.is_none() && poetry.is_none() {
        add_diagnostic(
            diagnostics,
            diagnostic_total,
            diagnostic_limit,
            location,
            "unsupported_manifest_shape",
            "pyproject.toml declares neither a PEP 621 project nor a Poetry package",
        )?;
        return Ok(());
    }
    let invalid_name = [project, poetry].into_iter().flatten().any(|table| {
        table
            .get("name")
            .is_some_and(|name| name.as_str().is_none_or(|name| name.trim().is_empty()))
    });
    if invalid_name {
        add_diagnostic(
            diagnostics,
            diagnostic_total,
            diagnostic_limit,
            location,
            "invalid_package_name",
            "Python project name must be a non-empty string",
        )?;
    }
    let name = project
        .and_then(|table| table.get("name"))
        .and_then(toml::Value::as_str)
        .filter(|name| !name.trim().is_empty())
        .or_else(|| {
            poetry
                .and_then(|table| table.get("name"))
                .and_then(toml::Value::as_str)
                .filter(|name| !name.trim().is_empty())
        });
    if name.is_none() && !invalid_name {
        add_diagnostic(
            diagnostics,
            diagnostic_total,
            diagnostic_limit,
            location,
            "missing_package_name",
            "Python project manifest does not declare a usable project name",
        )?;
    }
    let description = project
        .and_then(|table| table.get("description"))
        .and_then(toml::Value::as_str)
        .or_else(|| {
            poetry
                .and_then(|table| table.get("description"))
                .and_then(toml::Value::as_str)
        })
        .map(str::to_owned);
    if [project, poetry].into_iter().flatten().any(|table| {
        table
            .get("description")
            .is_some_and(|description| description.as_str().is_none())
    }) {
        add_diagnostic(
            diagnostics,
            diagnostic_total,
            diagnostic_limit,
            location,
            "invalid_description",
            "Python project description must be a string",
        )?;
    }
    // `[tool.uv.workspace].members` names subproject directories (or globs) relative to this manifest.
    let workspace_members = document
        .get("tool")
        .and_then(|tool| tool.get("uv")?.get("workspace")?.get("members"))
        .and_then(toml::Value::as_array)
        .map(|members| {
            members
                .iter()
                .filter_map(toml::Value::as_str)
                .map(str::to_owned)
                .collect()
        });
    if let Some(name) = name {
        insert_component(
            components,
            Component {
                workspace: location.workspace.clone(),
                name: Some(name.to_owned()),
                ecosystem: "python".into(),
                unit: "package".into(),
                root: location.root.clone(),
                manifest_path: location.manifest_path.clone(),
                description,
                workspace_members,
            },
        );
    }
    Ok(())
}

pub(super) fn parse_npm(
    content: &str,
    location: &ManifestLocation,
    components: &mut BTreeMap<(String, String, String), Component>,
    diagnostics: &mut Vec<ManifestDiagnosticView>,
    diagnostic_total: &mut usize,
    diagnostic_limit: usize,
) -> Result<()> {
    let document = match serde_json::from_str::<Value>(content) {
        Ok(Value::Object(document)) => Value::Object(document),
        _ => {
            add_diagnostic(
                diagnostics,
                diagnostic_total,
                diagnostic_limit,
                location,
                "malformed_manifest",
                "npm package manifest is not a JSON object",
            )?;
            return Ok(());
        }
    };
    let workspace_members = match document.get("workspaces") {
        None => None,
        Some(Value::Array(values)) => Some(parse_json_string_array(
            values,
            location,
            diagnostics,
            diagnostic_total,
            diagnostic_limit,
        )?),
        Some(Value::Object(workspaces)) => match workspaces.get("packages") {
            Some(Value::Array(values)) => Some(parse_json_string_array(
                values,
                location,
                diagnostics,
                diagnostic_total,
                diagnostic_limit,
            )?),
            _ => {
                add_diagnostic(
                    diagnostics,
                    diagnostic_total,
                    diagnostic_limit,
                    location,
                    "invalid_workspace_members",
                    "npm workspaces must declare a packages array",
                )?;
                Some(Vec::new())
            }
        },
        Some(_) => {
            add_diagnostic(
                diagnostics,
                diagnostic_total,
                diagnostic_limit,
                location,
                "invalid_workspace_members",
                "npm workspaces must be an array or an object with packages",
            )?;
            Some(Vec::new())
        }
    };
    let name = document
        .get("name")
        .and_then(Value::as_str)
        .filter(|name| !name.trim().is_empty());
    if document.get("name").is_some() && name.is_none() {
        add_diagnostic(
            diagnostics,
            diagnostic_total,
            diagnostic_limit,
            location,
            "invalid_package_name",
            "npm package name must be a non-empty string",
        )?;
    }
    if name.is_none() && workspace_members.is_none() && document.get("name").is_none() {
        add_diagnostic(
            diagnostics,
            diagnostic_total,
            diagnostic_limit,
            location,
            "missing_package_name",
            "npm package manifest does not declare a usable package name",
        )?;
    }
    let description = document
        .get("description")
        .and_then(Value::as_str)
        .map(str::to_owned);
    if document
        .get("description")
        .is_some_and(|description| !description.is_string())
    {
        add_diagnostic(
            diagnostics,
            diagnostic_total,
            diagnostic_limit,
            location,
            "invalid_description",
            "npm package description must be a string",
        )?;
    }
    if name.is_some() || workspace_members.is_some() {
        insert_component(
            components,
            Component {
                workspace: location.workspace.clone(),
                name: name.map(str::to_owned),
                ecosystem: "npm".into(),
                unit: if name.is_some() {
                    "package"
                } else {
                    "workspace"
                }
                .into(),
                root: location.root.clone(),
                manifest_path: location.manifest_path.clone(),
                description,
                workspace_members,
            },
        );
    }
    Ok(())
}

fn parse_json_string_array(
    values: &[Value],
    location: &ManifestLocation,
    diagnostics: &mut Vec<ManifestDiagnosticView>,
    diagnostic_total: &mut usize,
    diagnostic_limit: usize,
) -> Result<Vec<String>> {
    let mut members = Vec::new();
    for value in values {
        if let Some(member) = value.as_str() {
            members.push(member.to_owned());
        } else {
            add_diagnostic(
                diagnostics,
                diagnostic_total,
                diagnostic_limit,
                location,
                "invalid_workspace_member",
                "npm workspace members must be strings",
            )?;
        }
    }
    Ok(members)
}

pub(super) fn parse_pnpm_workspace(
    content: &str,
    location: &ManifestLocation,
    components: &mut BTreeMap<(String, String, String), Component>,
    diagnostics: &mut Vec<ManifestDiagnosticView>,
    diagnostic_total: &mut usize,
    diagnostic_limit: usize,
) -> Result<()> {
    let document = match serde_yaml::from_str::<serde_yaml::Value>(content) {
        Ok(serde_yaml::Value::Mapping(document)) => serde_yaml::Value::Mapping(document),
        _ => {
            add_diagnostic(
                diagnostics,
                diagnostic_total,
                diagnostic_limit,
                location,
                "malformed_manifest",
                "pnpm workspace manifest is not a YAML mapping",
            )?;
            return Ok(());
        }
    };
    let workspace_members = match document.get("packages") {
        Some(serde_yaml::Value::Sequence(values)) => {
            let mut members = Vec::new();
            for value in values {
                if let Some(member) = value.as_str() {
                    members.push(member.to_owned());
                } else {
                    add_diagnostic(
                        diagnostics,
                        diagnostic_total,
                        diagnostic_limit,
                        location,
                        "invalid_workspace_member",
                        "pnpm workspace members must be strings",
                    )?;
                }
            }
            members
        }
        _ => {
            add_diagnostic(
                diagnostics,
                diagnostic_total,
                diagnostic_limit,
                location,
                "missing_workspace_members",
                "pnpm workspace manifest must declare a packages sequence",
            )?;
            Vec::new()
        }
    };
    insert_component(
        components,
        Component {
            workspace: location.workspace.clone(),
            name: None,
            ecosystem: "npm".into(),
            unit: "workspace".into(),
            root: location.root.clone(),
            manifest_path: location.manifest_path.clone(),
            description: None,
            workspace_members: Some(workspace_members),
        },
    );
    Ok(())
}

pub(super) fn parse_go(
    content: &str,
    location: &ManifestLocation,
    components: &mut BTreeMap<(String, String, String), Component>,
    diagnostics: &mut Vec<ManifestDiagnosticView>,
    diagnostic_total: &mut usize,
    diagnostic_limit: usize,
) -> Result<()> {
    let module = content.lines().find_map(|line| {
        let line = line.trim();
        let rest = line.strip_prefix("module")?;
        if !rest.chars().next().is_some_and(char::is_whitespace) {
            return None;
        }
        let value = rest
            .trim()
            .split_once("//")
            .map_or(rest.trim(), |(value, _)| value.trim());
        if value.is_empty() || value.starts_with('(') {
            return Some(Err(()));
        }
        let module_value = value.split_whitespace().next().unwrap_or_default();
        let module = if module_value.starts_with('"') {
            match serde_json::from_str::<String>(module_value) {
                Ok(module) => module,
                Err(_) => return Some(Err(())),
            }
        } else {
            module_value.to_owned()
        };
        if module.trim().is_empty() {
            Some(Err(()))
        } else {
            Some(Ok(module))
        }
    });
    match module {
        Some(Ok(name)) => insert_component(
            components,
            Component {
                workspace: location.workspace.clone(),
                name: Some(name),
                ecosystem: "go".into(),
                unit: "package".into(),
                root: location.root.clone(),
                manifest_path: location.manifest_path.clone(),
                description: None,
                workspace_members: None,
            },
        ),
        Some(Err(())) => add_diagnostic(
            diagnostics,
            diagnostic_total,
            diagnostic_limit,
            location,
            "invalid_module_path",
            "Go module directive does not declare a usable module path",
        )?,
        None => add_diagnostic(
            diagnostics,
            diagnostic_total,
            diagnostic_limit,
            location,
            "missing_module_directive",
            "Go module manifest does not declare a module directive",
        )?,
    }
    Ok(())
}
