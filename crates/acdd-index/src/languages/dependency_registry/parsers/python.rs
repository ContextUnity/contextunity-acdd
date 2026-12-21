use super::super::parser::{Ecosystem, ManifestParser, ParsedManifest};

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
        ]
    }

    fn parse(&self, filename: &str, content: &str) -> ParsedManifest {
        let mut parsed = ParsedManifest::new(Ecosystem::Python);
        let base = filename.rsplit('/').next().unwrap_or(filename);
        if base.starts_with("requirements") && base.ends_with(".txt") {
            parsed.extend_dependencies(content.lines().filter_map(normalize_package_name));
        } else if base == "setup.cfg" {
            parse_setup_cfg(content, &mut parsed);
        } else if base == "pyproject.toml" {
            parse_pyproject_toml(content, &mut parsed);
        } else if base == "pyrightconfig.json" {
            super::super::python_roots::parse_pyright_config(content, &mut parsed);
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
    for item in items {
        if let Some(pkg) = item.as_str().and_then(normalize_package_name) {
            parsed.push_dependency(pkg);
        }
    }
}

fn collect_toml_table_keys(table: Option<&toml::Table>, parsed: &mut ParsedManifest) {
    let Some(entries) = table else {
        return;
    };
    for key in entries.keys() {
        if key != "python" {
            if let Some(pkg) = normalize_package_name(key) {
                parsed.push_dependency(pkg);
            }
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
            parsed.extend_dependencies(line.lines().filter_map(normalize_package_name));
        } else if let Some((key, value)) = line.split_once('=') {
            active = section == "options.extras_require"
                || (section == "options"
                    && matches!(
                        key.trim(),
                        "install_requires" | "setup_requires" | "tests_require"
                    ));
            if active {
                parsed.extend_dependencies(value.lines().filter_map(normalize_package_name));
            }
        } else {
            active = false;
        }
    }
}
