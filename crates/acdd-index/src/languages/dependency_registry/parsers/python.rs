use super::super::parser::{Ecosystem, ManifestParser, ParsedManifest};
use std::collections::HashSet;

/// Parser for Python manifests (`pyproject.toml`, `pyrightconfig.json`, `requirements*.txt`, `setup.cfg`, `Pipfile`).
pub(crate) struct PythonParser;

/// Shared Python manifest parser instance.
pub(crate) static PYTHON_PARSER: PythonParser = PythonParser;

impl ManifestParser for PythonParser {
    fn filenames(&self) -> &'static [&'static str] {
        &[
            "pyproject.toml",
            "pyrightconfig.json",
            "requirements*.txt",
            "setup.cfg",
            "Pipfile",
            "uv.lock",
        ]
    }

    fn parse(&self, filename: &str, content: &str) -> ParsedManifest {
        let mut parsed = ParsedManifest::new(Ecosystem::Python);
        let base = filename.rsplit('/').next().unwrap_or(filename);
        if base.starts_with("requirements") && base.ends_with(".txt") {
            parsed.extend_dependencies(content.lines().flat_map(requirement_names));
        } else if base == "setup.cfg" {
            parse_setup_cfg(content, &mut parsed);
        } else if base == "pyproject.toml" {
            parse_pyproject_toml(content, &mut parsed);
        } else if base == "pyrightconfig.json" {
            super::super::python_roots::parse_pyright_config(content, &mut parsed);
        } else if base == "uv.lock" {
            parse_uv_lock(content, &mut parsed);
        } else if base == "Pipfile" {
            parse_pipfile(content, &mut parsed);
        }
        parsed.finish()
    }
}

/// Normalizes a PEP 508 requirement string into a canonical underscore-separated package name.
pub(crate) fn normalize_package_name(requirement: &str) -> Option<String> {
    let requirement = requirement.trim();
    let requirement = if requirement.starts_with("-e ") || requirement.starts_with("--editable ") {
        requirement.split("#egg=").nth(1)?
    } else {
        requirement
    };
    if !requirement.as_bytes().first()?.is_ascii_alphanumeric() {
        return None;
    }
    let name = requirement
        .split(|ch: char| !(ch.is_ascii_alphanumeric() || matches!(ch, '-' | '_' | '.')))
        .next()?;
    let tail = &requirement[name.len()..];
    if tail.chars().next().is_some_and(|ch| {
        !ch.is_whitespace() && !matches!(ch, '[' | '<' | '>' | '=' | '!' | '~' | ';' | '@')
    }) || [".whl", ".tar.gz", ".zip"]
        .iter()
        .any(|suffix| name.ends_with(suffix))
    {
        return None;
    }
    Some(name.to_ascii_lowercase().replace(['-', '.'], "_"))
}

fn collect_toml_string_array(value: Option<&toml::Value>, parsed: &mut ParsedManifest) {
    let Some(items) = value.and_then(toml::Value::as_array) else {
        return;
    };
    parsed.extend_dependencies(
        items
            .iter()
            .filter_map(toml::Value::as_str)
            .flat_map(requirement_names),
    );
}

/// Records every third-party package a `uv.lock` resolves, including the dependencies of workspace members.
///
/// Local (`editable`/`virtual`/`directory`/`path`) packages are the workspace's own code: they are neither
/// recorded themselves nor as another package's dependency edge, while their third-party edges are kept.
fn parse_uv_lock(source: &str, parsed: &mut ParsedManifest) {
    let Ok(root) = toml::from_str::<toml::Table>(source) else {
        parsed.mark_malformed();
        return;
    };
    let packages: Vec<&toml::Table> = root
        .get("package")
        .and_then(toml::Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(toml::Value::as_table)
        .collect();
    let is_local = |package: &toml::Table| {
        package
            .get("source")
            .and_then(toml::Value::as_table)
            .is_some_and(|source| {
                ["editable", "virtual", "directory", "path"]
                    .iter()
                    .any(|kind| source.contains_key(*kind))
            })
    };
    let local_members: HashSet<String> = packages
        .iter()
        .filter(|package| is_local(package))
        .filter_map(|package| normalize_package_name(package.get("name")?.as_str()?))
        .collect();
    for package in packages {
        let own = package.get("name").filter(|_| !is_local(package));
        let dependencies = package
            .get("dependencies")
            .and_then(toml::Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(|dependency| dependency.get("name"))
            .filter(|name| {
                !name
                    .as_str()
                    .and_then(normalize_package_name)
                    .is_some_and(|name| local_members.contains(&name))
            });
        parsed.extend_dependencies(
            own.into_iter()
                .chain(dependencies)
                .filter_map(toml::Value::as_str)
                .flat_map(requirement_names),
        );
    }
}

fn collect_toml_table_keys(table: Option<&toml::Table>, parsed: &mut ParsedManifest) {
    let Some(entries) = table else {
        return;
    };
    for key in entries.keys() {
        if key != "python" {
            parsed.extend_dependencies(requirement_names(key));
        }
    }
}

fn parse_pyproject_project_table(project: &toml::Table, parsed: &mut ParsedManifest) {
    if let Some(name) = project.get("name").and_then(toml::Value::as_str) {
        parsed.push_own_package(name);
    }
    if let Some(scripts) = project.get("scripts").and_then(toml::Value::as_table) {
        for (name, target) in scripts {
            if let Some(target) = target.as_str() {
                parsed.push_entrypoint(name.clone(), target, true);
            }
        }
    }
    collect_toml_string_array(project.get("dependencies"), parsed);
    if let Some(optional) = project
        .get("optional-dependencies")
        .and_then(toml::Value::as_table)
    {
        for group in optional.values() {
            collect_toml_string_array(Some(group), parsed);
        }
    }
}

fn parse_pyproject_poetry_table(poetry: &toml::Table, parsed: &mut ParsedManifest) {
    if let Some(name) = poetry.get("name").and_then(toml::Value::as_str) {
        if !parsed.own_packages.iter().any(|existing| existing == name) {
            parsed.push_own_package(name);
        }
    }
    collect_toml_table_keys(
        poetry.get("dependencies").and_then(toml::Value::as_table),
        parsed,
    );
    collect_toml_table_keys(
        poetry
            .get("dev-dependencies")
            .and_then(toml::Value::as_table),
        parsed,
    );
    if let Some(groups) = poetry.get("group").and_then(toml::Value::as_table) {
        for group in groups.values().filter_map(toml::Value::as_table) {
            collect_toml_table_keys(
                group.get("dependencies").and_then(toml::Value::as_table),
                parsed,
            );
        }
    }
}

fn parse_pyproject_toml(source: &str, parsed: &mut ParsedManifest) {
    let Ok(root) = toml::from_str::<toml::Table>(source) else {
        parsed.mark_malformed();
        return;
    };
    if let Some(project) = root.get("project").and_then(toml::Value::as_table) {
        parse_pyproject_project_table(project, parsed);
    }
    if let Some(groups) = root
        .get("dependency-groups")
        .and_then(toml::Value::as_table)
    {
        for group in groups.values() {
            collect_toml_string_array(Some(group), parsed);
        }
    }
    if let Some(build_system) = root.get("build-system").and_then(toml::Value::as_table) {
        collect_toml_string_array(build_system.get("requires"), parsed);
    }
    if let Some(poetry) = root
        .get("tool")
        .and_then(toml::Value::as_table)
        .and_then(|tool| tool.get("poetry"))
        .and_then(toml::Value::as_table)
    {
        parse_pyproject_poetry_table(poetry, parsed);
    }
    super::super::python_roots::collect_pyproject_import_roots(&root, parsed);
}

fn parse_pipfile(source: &str, parsed: &mut ParsedManifest) {
    let Ok(root) = toml::from_str::<toml::Table>(source) else {
        parsed.mark_malformed();
        return;
    };
    collect_toml_table_keys(root.get("packages").and_then(toml::Value::as_table), parsed);
    collect_toml_table_keys(
        root.get("dev-packages").and_then(toml::Value::as_table),
        parsed,
    );
}

fn parse_setup_cfg(source: &str, parsed: &mut ParsedManifest) {
    let mut section = "";
    let mut active = false;
    for raw in source.lines() {
        let line = raw.trim();
        if line.starts_with(['#', ';']) || line.is_empty() {
            continue;
        }
        if let Some(name) = line
            .strip_prefix('[')
            .and_then(|line| line.strip_suffix(']'))
        {
            section = name;
            active = false;
        } else if raw.starts_with(char::is_whitespace) && active {
            parsed.extend_dependencies(line.lines().flat_map(requirement_names));
        } else if let Some((key, value)) = line.split_once('=') {
            active = section == "options.extras_require"
                || (section == "options"
                    && matches!(
                        key.trim(),
                        "install_requires" | "setup_requires" | "tests_require"
                    ));
            if active {
                parsed.extend_dependencies(value.lines().flat_map(requirement_names));
            }
        } else {
            active = false;
        }
    }
}

/// `(normalized distribution, required extra, import module)`; an empty extra applies to every install.
const PYPI_IMPORT_ALIASES: &[(&str, &str, &str)] = &[
    ("python_dotenv", "", "dotenv"),
    ("psycopg2_binary", "", "psycopg2"),
    ("pyyaml", "", "yaml"),
    ("grpcio", "", "grpc"),
    ("protobuf", "", "google.protobuf"),
    ("beautifulsoup4", "", "bs4"),
    ("python_telegram_bot", "", "telegram"),
    ("python_jose", "", "jose"),
    ("argon2_cffi", "", "argon2"),
    ("ag_ui_protocol", "", "ag_ui"),
    ("psycopg", "pool", "psycopg_pool"),
    ("django_treebeard", "", "treebeard"),
];

/// The normalized distribution of a PEP 508 `requirement` followed by the import modules it provides.
fn requirement_names(requirement: &str) -> Vec<String> {
    let Some(distribution) = normalize_package_name(requirement) else {
        return Vec::new();
    };
    let extras = requirement
        .split_once('[')
        .and_then(|(_, rest)| rest.split_once(']'))
        .map_or("", |(extras, _)| extras);
    let imports = PYPI_IMPORT_ALIASES
        .iter()
        .filter(|(dist, extra, _)| {
            *dist == distribution
                && (extra.is_empty() || extras.split(',').any(|given| given.trim() == *extra))
        })
        .map(|(_, _, module)| (*module).to_owned());
    std::iter::once(distribution.clone())
        .chain(imports)
        .collect()
}
