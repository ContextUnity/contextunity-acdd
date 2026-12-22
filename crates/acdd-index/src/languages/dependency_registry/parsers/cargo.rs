use super::super::parser::{Ecosystem, ManifestParser, ParsedManifest, RustManifestInfo};

/// Parser for `Cargo.toml` manifests.
pub(crate) struct CargoParser;

/// Shared `Cargo.toml` manifest parser instance.
pub(crate) static CARGO_PARSER: CargoParser = CargoParser;

impl ManifestParser for CargoParser {
    fn filenames(&self) -> &'static [&'static str] {
        &["Cargo.toml", "Cargo.lock"]
    }

    fn parse(&self, filename: &str, content: &str) -> ParsedManifest {
        let mut parsed = ParsedManifest::new(Ecosystem::Rust);
        if filename == "Cargo.lock" {
            parse_cargo_lock(content, &mut parsed);
            return parsed.finish();
        }
        let Ok(root) = toml::from_str::<toml::Table>(content) else {
            parsed.mark_malformed();
            return parsed;
        };

        let package_name = root
            .get("package")
            .and_then(toml::Value::as_table)
            .and_then(|pkg| pkg.get("name"))
            .and_then(toml::Value::as_str)
            .filter(|name| is_valid_cargo_ident(name));
        if let Some(name) = package_name {
            parsed.push_own_package(name);
        }

        parsed.set_rust_info(resolve_rust_manifest_info(&root, package_name));
        parsed.extend_dependencies(collect_cargo_dependencies(&root));
        parsed
    }
}

fn is_valid_cargo_ident(name: &str) -> bool {
    !name.is_empty()
        && name
            .chars()
            .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-'))
}

fn resolve_rust_manifest_info(root: &toml::Table, package_name: Option<&str>) -> RustManifestInfo {
    let autolib = root
        .get("package")
        .and_then(toml::Value::as_table)
        .and_then(|pkg| pkg.get("autolib"));
    let lib_table = root.get("lib").and_then(toml::Value::as_table);
    let lib_name = lib_table.and_then(|lib| lib.get("name").and_then(toml::Value::as_str));
    let lib_path = lib_table.and_then(|lib| lib.get("path").and_then(toml::Value::as_str));

    let autolib_valid = autolib.is_none_or(toml::Value::is_bool);
    let autolib_allows = autolib.and_then(toml::Value::as_bool) != Some(false)
        || root.get("lib").is_some_and(toml::Value::is_table);
    let lib_name_valid = lib_table
        .and_then(|lib| lib.get("name"))
        .is_none_or(|val| val.as_str().is_some_and(is_valid_cargo_ident));
    let lib_path_valid = lib_table.and_then(|lib| lib.get("path")).is_none_or(|val| {
        val.as_str()
            .is_some_and(|p| matches!(p, "src/lib.rs" | "./src/lib.rs"))
    });

    let crate_ident = (autolib_valid
        && autolib_allows
        && lib_name_valid
        && lib_path_valid
        && package_name.is_some())
    .then(|| lib_name.or(package_name).map(|name| name.replace('-', "_")))
    .flatten();

    let root_crate = crate_ident
        .clone()
        .filter(|_| lib_path.is_none_or(|path| matches!(path, "src/lib.rs" | "./src/lib.rs")));
    let package_library = crate_ident.filter(|_| lib_path.is_none_or(|path| path == "src/lib.rs"));

    RustManifestInfo {
        package_library,
        root_crate,
    }
}

fn collect_cargo_dependencies(root: &toml::Table) -> Vec<String> {
    let mut deps = Vec::new();
    collect_dep_sections(root, &mut deps);
    if let Some(ws_deps) = root
        .get("workspace")
        .and_then(toml::Value::as_table)
        .and_then(|ws| ws.get("dependencies"))
        .and_then(toml::Value::as_table)
    {
        deps.extend(ws_deps.keys().map(|name| name.replace('-', "_")));
    }
    if let Some(targets) = root.get("target").and_then(toml::Value::as_table) {
        for target_tbl in targets.values().filter_map(toml::Value::as_table) {
            collect_dep_sections(target_tbl, &mut deps);
        }
    }
    deps.retain(|name| !name.is_empty());
    deps.sort_unstable();
    deps.dedup();
    deps
}

fn collect_dep_sections(table: &toml::Table, out: &mut Vec<String>) {
    for section in ["dependencies", "dev-dependencies", "build-dependencies"] {
        if let Some(entries) = table.get(section).and_then(toml::Value::as_table) {
            out.extend(entries.keys().map(|name| name.replace('-', "_")));
        }
    }
}

/// Names the registry and git packages a `Cargo.lock` resolves; workspace and path members carry no `source`.
fn parse_cargo_lock(content: &str, parsed: &mut ParsedManifest) {
    let Ok(root) = toml::from_str::<toml::Table>(content) else {
        parsed.mark_malformed();
        return;
    };
    let packages = root.get("package").and_then(toml::Value::as_array);
    parsed.extend_dependencies(
        packages
            .into_iter()
            .flatten()
            .filter_map(toml::Value::as_table)
            .filter(|package| package.contains_key("source"))
            .filter_map(|package| package.get("name")?.as_str())
            .map(|name| name.replace('-', "_")),
    );
}
