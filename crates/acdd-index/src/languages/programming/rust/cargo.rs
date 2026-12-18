use crate::languages::types::module_stem;

#[derive(Default)]
struct CargoManifestState {
    package_name: Option<String>,
    library_name: Option<String>,
    invalid_name: bool,
    library_path: Option<String>,
    autolib: Option<bool>,
    explicit_library: bool,
    invalid_layout: bool,
    dependencies: Vec<String>,
}

impl CargoManifestState {
    fn record_pair(&mut self, path: &str, value: tree_sitter::Node<'_>, content: &str) {
        self.explicit_library |= path.starts_with("lib.");
        match path {
            "lib.path" => {
                let declared =
                    crate::languages::manifests::toml_manifest::toml_string(value, content);
                self.invalid_layout |= self.library_path.is_some()
                    || !matches!(declared.as_deref(), Some("src/lib.rs" | "./src/lib.rs"));
                self.library_path = declared;
            }
            "package.autolib" => self.record_autolib(value, content),
            "package.name" | "lib.name" => self.record_name(path, value, content),
            _ => {}
        }
        if let Some(name) = dependency_name_from_path(path) {
            let normalized = name.replace('-', "_");
            if !normalized.is_empty() {
                self.dependencies.push(normalized);
            }
        }
    }

    fn record_autolib(&mut self, value: tree_sitter::Node<'_>, content: &str) {
        let declared = match &content[value.byte_range()] {
            "true" => Some(true),
            "false" => Some(false),
            _ => None,
        };
        self.invalid_layout |= self.autolib.is_some() || declared.is_none();
        self.autolib = declared;
        if declared == Some(false) {
            self.explicit_library |= has_explicit_lib_table(value, content);
        }
    }

    fn record_name(&mut self, path: &str, value: tree_sitter::Node<'_>, content: &str) {
        let name = crate::languages::manifests::toml_manifest::toml_string(value, content);
        let slot = if path == "package.name" {
            &mut self.package_name
        } else {
            &mut self.library_name
        };
        self.invalid_name |= slot.is_some()
            || name.as_deref().is_none_or(|name| {
                name.is_empty()
                    || !name
                        .chars()
                        .all(|ch| ch.is_alphanumeric() || matches!(ch, '_' | '-'))
            });
        *slot = name;
    }

    fn finish(mut self) -> (Option<String>, Vec<String>) {
        self.dependencies.sort();
        self.dependencies.dedup();
        let crate_name = if self.invalid_name
            || self.invalid_layout
            || (self.autolib == Some(false) && !self.explicit_library)
            || self.package_name.is_none()
        {
            None
        } else {
            self.library_name
                .or(self.package_name)
                .map(|name| name.replace('-', "_"))
        };
        (crate_name, self.dependencies)
    }
}

fn has_explicit_lib_table(mut document: tree_sitter::Node<'_>, content: &str) -> bool {
    while let Some(parent) = document.parent() {
        document = parent;
    }
    let mut cursor = document.walk();
    let found = document.named_children(&mut cursor).any(|node| {
        node.kind() == "table"
            && node.named_child(0).is_some_and(|header| {
                matches!(&content[header.byte_range()], "lib" | "'lib'" | "\"lib\"")
            })
    });
    found
}

fn dependency_name_from_path(path: &str) -> Option<&str> {
    let parts: Vec<_> = path.split('.').collect();
    let is_dep_section = |section: &str| {
        matches!(
            section,
            "dependencies" | "dev-dependencies" | "build-dependencies"
        )
    };
    match parts.as_slice() {
        [section, name, ..] if is_dep_section(section) => Some(*name),
        ["workspace", "dependencies", name, ..] => Some(*name),
        ["target", _, section, name, ..] if is_dep_section(section) => Some(*name),
        _ => None,
    }
}

pub(crate) fn cargo_manifest_metadata(content: &str) -> (Option<String>, Vec<String>) {
    let mut state = CargoManifestState::default();
    crate::languages::manifests::toml_manifest::visit_toml_pairs(content, &mut |path, value| {
        state.record_pair(path, value, content);
    });
    state.finish()
}

static RUST_STD_MEMBERS: std::sync::OnceLock<
    std::collections::HashMap<String, std::collections::HashSet<String>>,
> = std::sync::OnceLock::new();

static RUST_CARGO_TYPES: std::sync::OnceLock<std::collections::HashSet<String>> =
    std::sync::OnceLock::new();

pub fn is_registered_rust_type(name: &str) -> bool {
    let colon_name = name.replace('.', "::");
    let dot_name = name.replace("::", ".");
    let short = name.rsplit("::").next().unwrap_or(name);
    let short = short.rsplit('.').next().unwrap_or(short);
    rust_std_members().contains_key(name)
        || rust_std_members().contains_key(&colon_name)
        || rust_std_members().contains_key(&dot_name)
        || rust_std_members().contains_key(short)
        || rust_cargo_types().contains(name)
        || rust_cargo_types().contains(&colon_name)
        || rust_cargo_types().contains(&dot_name)
}

fn rust_cargo_types() -> &'static std::collections::HashSet<String> {
    RUST_CARGO_TYPES.get_or_init(|| {
        let cargo_manifest = crate::languages::manifests::FrameworkManifest::parse(
            "rust-cargo".to_owned(),
            "toml",
            include_str!("../../manifests/rust/rust-cargo.toml"),
        )
        .expect("rust-cargo.toml must be valid");
        let mut types = std::collections::HashSet::new();
        for rule in cargo_manifest.class_hierarchy_receivers {
            for base in rule.bases {
                if rule.provider == "rayon" && matches!(base.as_str(), "Vec" | "Slice") {
                    continue;
                }
                if matches!(base.as_str(), "serde_json" | "serde_yaml") {
                    continue;
                }
                if base.contains("::") {
                    types.insert(base.replace("::", "."));
                    types.insert(base);
                }
            }
        }
        types
    })
}

pub(super) fn rust_std_members(
) -> &'static std::collections::HashMap<String, std::collections::HashSet<String>> {
    RUST_STD_MEMBERS.get_or_init(|| {
        let manifest = crate::languages::manifests::FrameworkManifest::parse(
            "rust-std".to_owned(),
            "toml",
            include_str!("../../manifests/rust/rust-std.toml"),
        )
        .expect("rust-std.toml must be valid");
        let mut members: std::collections::HashMap<String, std::collections::HashSet<String>> =
            std::collections::HashMap::new();
        for rule in manifest.class_hierarchy_receivers {
            for base in rule.bases {
                let short = base.rsplit("::").next().unwrap_or(&base);
                let include_short = matches!(
                    short,
                    "Option"
                        | "Result"
                        | "Vec"
                        | "String"
                        | "Box"
                        | "ToOwned"
                        | "ToString"
                        | "Into"
                        | "From"
                        | "AsRef"
                        | "AsMut"
                        | "Deref"
                        | "DerefMut"
                        | "Clone"
                        | "Default"
                        | "Display"
                        | "Debug"
                        | "Iterator"
                        | "Drop"
                        | "Slice"
                        | "Tuple"
                        | "Range"
                        | "str"
                        | "Path"
                        | "PathBuf"
                        | "Rc"
                        | "Arc"
                        | "Cow"
                        | "VecDeque"
                        | "HashMap"
                        | "HashSet"
                        | "BTreeMap"
                        | "BTreeSet"
                        | "OsStr"
                        | "OsString"
                );
                let dotted = base.replace("::", ".");
                let candidates: [&str; 3] = [
                    base.as_str(),
                    dotted.as_str(),
                    if include_short { short } else { base.as_str() },
                ];
                for name in candidates {
                    members
                        .entry(name.to_owned())
                        .or_default()
                        .extend(rule.members.iter().cloned());
                }
            }
        }
        members
    })
}

pub(super) fn normalize_crate_relative_import(local: &str, module: &str) -> (String, bool) {
    let tail = module.strip_prefix("crate::").unwrap_or("");
    let crate_prefix = if let Some((before_src, _)) = local.split_once("/src/") {
        format!("{}.src", before_src.replace('/', "."))
    } else if local.starts_with("src/") {
        "src".to_string()
    } else if local.contains('/') {
        local
            .split_once('/')
            .map_or("src", |(first, _)| first)
            .replace('/', ".")
    } else {
        rust_module_name(local)
    };
    let ns = if tail.is_empty() || tail == "*" {
        crate_prefix
    } else {
        format!("{crate_prefix}.{}", tail.replace("::", "."))
    };
    (ns, true)
}

pub(super) fn normalize_self_relative_import(local: &str, module: &str) -> (String, bool) {
    let tail = module.strip_prefix("self::").unwrap_or("");
    let ns = if tail.is_empty() || tail == "*" {
        rust_module_name(local)
    } else {
        format!("{}.{}", rust_module_name(local), tail.replace("::", "."))
    };
    (ns, true)
}

pub(super) fn normalize_super_relative_import(local: &str, module: &str) -> Option<(String, bool)> {
    let mut base = rust_module_name(local)
        .split('.')
        .map(str::to_owned)
        .collect::<Vec<_>>();
    let mut tail = module;
    while let Some(rest) = tail.strip_prefix("super::") {
        base.pop()?;
        tail = rest;
    }
    if tail == "super" {
        base.pop()?;
        tail = "";
    }
    if !tail.is_empty() && tail != "*" {
        base.push(tail.replace("::", "."));
    }
    Some((base.join("."), true))
}

fn find_workspace_crate_prefix(root: Option<&std::path::Path>, first: &str) -> Option<String> {
    let root = root?;
    let hyphenated = first.contains('_').then(|| first.replace('_', "-"));
    for prefix in ["crates", "packages", "libs", "modules", ""] {
        for crate_dir in std::iter::once(first).chain(hyphenated.as_deref()) {
            let candidate = if prefix.is_empty() {
                std::path::PathBuf::from(crate_dir).join("src")
            } else {
                std::path::PathBuf::from(prefix).join(crate_dir).join("src")
            };
            if root.join(&candidate).exists() {
                return Some(
                    candidate
                        .to_string_lossy()
                        .replace('\\', "/")
                        .replace('/', "."),
                );
            }
        }
    }
    None
}

fn is_local_child_module(root: Option<&std::path::Path>, local: &str, first: &str) -> bool {
    let Some(root) = root else {
        return false;
    };
    let owner_path = std::path::Path::new(local);
    let parent = owner_path
        .parent()
        .unwrap_or_else(|| std::path::Path::new(""));
    let directory = if matches!(
        owner_path.file_name().and_then(|name| name.to_str()),
        Some("mod.rs" | "lib.rs" | "main.rs")
    ) {
        parent.to_path_buf()
    } else {
        owner_path.with_extension("")
    };
    let directory = root.join(directory);
    directory.join(format!("{first}.rs")).is_file()
        || directory.join(first).join("mod.rs").is_file()
}

pub(super) fn normalize_bare_or_crate_import(
    is_external: impl FnOnce(&str) -> bool,
    root: Option<&std::path::Path>,
    local: &str,
    module: &str,
) -> (String, bool) {
    let (first, tail) = module.split_once("::").unwrap_or((module, ""));
    if let Some(crate_mod) = find_workspace_crate_prefix(root, first) {
        let full = if tail.is_empty() || tail == "*" {
            crate_mod
        } else {
            format!("{crate_mod}.{}", tail.replace("::", "."))
        };
        (full, false)
    } else if is_local_child_module(root, local, first) {
        let owner_module = rust_module_name(local);
        let owner_module = owner_module
            .strip_suffix(".lib")
            .or_else(|| owner_module.strip_suffix(".main"))
            .unwrap_or(&owner_module);
        let module = module.strip_suffix("::*").unwrap_or(module);
        (
            format!("{owner_module}.{}", module.replace("::", ".")),
            true,
        )
    } else if is_external(first) {
        (module.replace("::", "."), false)
    } else if root.is_none() && !local.contains('/') {
        (
            format!("{}.{}", rust_module_name(local), module.replace("::", ".")),
            true,
        )
    } else {
        (module.replace("::", "."), false)
    }
}

pub(super) fn rust_module_name(path: &str) -> String {
    let mut stem = module_stem(path);
    while let Some(parent) = stem.strip_suffix("/mod") {
        stem = parent;
    }
    stem.replace('/', ".")
}
