#[path = "build_manifests.rs"]
mod build_manifests;
#[path = "build_vocabularies.rs"]
mod build_vocabularies;

fn main() {
    generate_profiles();
    if std::env::var_os("CARGO_FEATURE_LANG_PROTO").is_none() {
        return;
    }
    let proto_src = std::path::Path::new("vendor/tree-sitter-proto/src");
    let mut c_config = cc::Build::new();
    c_config.include(proto_src).std("c11").warnings(false);
    c_config
        .flag_if_supported("-Wno-unused-parameter")
        .flag_if_supported("-Wno-unused-but-set-variable")
        .flag_if_supported("-Wno-trigraphs");
    c_config.file(proto_src.join("parser.c"));
    c_config.compile("tree-sitter-proto");
    println!("cargo:rerun-if-changed=vendor/tree-sitter-proto/src/parser.c");
}

struct Profile {
    name: String,
    path: std::path::PathBuf,
    family: Option<String>,
}

enum Entry {
    Profile(Profile),
    Family(std::path::PathBuf),
    Skip,
}

fn classify_entry(path: &std::path::Path, manifest: &str) -> Entry {
    let is_dir = path.is_dir();
    if !is_dir && path.extension().and_then(|p| p.to_str()) != Some("rs") {
        return Entry::Skip;
    }
    let name = path
        .file_stem()
        .and_then(|p| p.to_str())
        .expect("UTF-8 profile name");
    let declared = manifest_declares_feature(manifest, &format!("lang-{name}"));
    let module = if is_dir {
        let module = path.join("mod.rs");
        if !(module.is_file() && declared) {
            return Entry::Family(path.to_path_buf());
        }
        module
    } else {
        path.to_path_buf()
    };
    if name == "mod" || !declared {
        return Entry::Skip;
    }
    assert!(
        name.bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_')
            && name.as_bytes()[0].is_ascii_lowercase(),
        "invalid language profile filename: {name}"
    );
    Entry::Profile(Profile {
        name: name.to_owned(),
        path: module
            .canonicalize()
            .expect("canonical language profile path"),
        family: None,
    })
}

/// Finds profiles directly under `directory` or one level down in family directories.
fn discover_profiles(
    directory: &std::path::Path,
    family: Option<&str>,
    manifest: &str,
    profiles: &mut Vec<Profile>,
) {
    println!("cargo:rerun-if-changed={}", directory.display());
    for entry in std::fs::read_dir(directory).expect("read language profile directory") {
        let path = entry.expect("read language profile entry").path();
        match classify_entry(&path, manifest) {
            Entry::Profile(profile) => profiles.push(Profile {
                family: family.map(str::to_owned),
                ..profile
            }),
            Entry::Family(path) if family.is_none() => {
                let name = path.file_name().and_then(|p| p.to_str());
                discover_profiles(&path, name, manifest, profiles);
            }
            Entry::Family(_) | Entry::Skip => {}
        }
    }
}

fn profile_registry_source(profiles: &[Profile], enabled: &[&Profile]) -> String {
    let mut source = String::new();
    for (heading, constant, list) in [
        (
            "recognized by this build",
            "AVAILABLE_LANGUAGE_FEATURES",
            profiles.iter().collect::<Vec<_>>(),
        ),
        (
            "compiled into this build",
            "ENABLED_LANGUAGE_FEATURES",
            enabled.to_vec(),
        ),
    ] {
        source.push_str(&format!(
            "/// Language features {heading}.\npub const {constant}: &[&str] = &[\n"
        ));
        for profile in list {
            source.push_str(&format!("\"lang-{}\",\n", profile.name));
        }
        source.push_str("];\n");
    }
    let mut families = std::collections::BTreeMap::<Option<&str>, Vec<&Profile>>::new();
    for profile in enabled {
        families
            .entry(profile.family.as_deref())
            .or_default()
            .push(profile);
    }
    for (family, members) in &families {
        if let Some(family) = family {
            source.push_str(&format!(
                "/// Language profiles grouped in the `{family}` family.\npub mod {family} {{\n"
            ));
        }
        for Profile { name, path, .. } in members {
            let vis = if name == "rust" || name == "html" {
                "pub"
            } else {
                "pub(crate)"
            };
            source.push_str(&format!(
                "/// {name} language profile and extraction rules.\n#[path = {:?}] {vis} mod {name};\n",
                path.to_str().expect("UTF-8 profile path")
            ));
        }
        if family.is_some() {
            source.push_str("}\n");
        }
    }
    source.push_str("static PROFILE_GROUPS: &[&[&dyn LanguageProfile]] = &[\n");
    for profile in enabled {
        if let Some(family) = &profile.family {
            source.push_str(&format!("{family}::"));
        }
        source.push_str(&format!("{}::PROFILES,\n", profile.name));
    }
    source.push_str("];\n");
    source
}

fn generate_profiles() {
    let manifest = std::fs::read_to_string("Cargo.toml").expect("read Cargo manifest");
    let mut profiles = Vec::new();
    discover_profiles(
        std::path::Path::new("src/languages"),
        None,
        &manifest,
        &mut profiles,
    );
    profiles.sort_by(|a, b| a.name.cmp(&b.name));
    for pair in profiles.windows(2) {
        assert_ne!(
            pair[0].name, pair[1].name,
            "language profile is declared more than once: {}",
            pair[0].name
        );
    }
    let enabled: Vec<_> = profiles
        .iter()
        .filter(|profile| {
            let variable = format!("CARGO_FEATURE_LANG_{}", profile.name.to_ascii_uppercase());
            println!("cargo:rerun-if-env-changed={variable}");
            std::env::var_os(variable).is_some()
        })
        .collect();

    emit_language_profile_digest(&enabled);

    let output =
        std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo output directory"));
    std::fs::write(
        output.join("language_profiles.rs"),
        profile_registry_source(&profiles, &enabled),
    )
    .expect("write language registry");
}

fn emit_language_profile_digest(enabled: &[&Profile]) {
    use sha2::Digest;

    let mut fingerprint_files = vec![
        std::path::PathBuf::from("../../Cargo.lock"),
        std::path::PathBuf::from("../../Cargo.toml"),
        std::path::PathBuf::from("../acdd-core/Cargo.toml"),
        std::path::PathBuf::from("Cargo.toml"),
        std::path::PathBuf::from("build.rs"),
        std::path::PathBuf::from("build_manifests.rs"),
        std::path::PathBuf::from("build_vocabularies.rs"),
    ];
    let output =
        std::path::PathBuf::from(std::env::var_os("OUT_DIR").expect("Cargo output directory"));
    fingerprint_files.extend(build_manifests::generate_framework_manifests_to(
        std::path::Path::new("src/languages/manifests"),
        &output,
    ));
    fingerprint_files.extend(build_vocabularies::generate_vocabularies_to(
        std::path::Path::new("vocabularies"),
        &output,
    ));

    let mut pending = vec![
        std::path::PathBuf::from("../acdd-core/src"),
        std::path::PathBuf::from("src"),
    ];
    while let Some(dir) = pending.pop() {
        println!("cargo:rerun-if-changed={}", dir.display());
        for entry in std::fs::read_dir(&dir).expect("read profile fingerprint directory") {
            let entry = entry.expect("read profile fingerprint entry");
            let path = entry.path();
            if entry
                .file_type()
                .expect("read profile fingerprint type")
                .is_dir()
            {
                pending.push(path);
            } else if matches!(
                path.extension().and_then(|e| e.to_str()),
                Some("rs" | "toml")
            ) {
                fingerprint_files.push(path);
            }
        }
    }
    fingerprint_files.sort();
    fingerprint_files.dedup();

    let mut digest = sha2::Sha256::new();
    for Profile { name, .. } in enabled {
        digest.update(format!("lang-{name}"));
        digest.update([0]);
    }
    for path in fingerprint_files {
        println!("cargo:rerun-if-changed={}", path.display());
        let contents = std::fs::read(&path).expect("read profile fingerprint input");
        digest.update(
            path.to_str()
                .expect("UTF-8 profile fingerprint path")
                .replace('\\', "/")
                .as_bytes(),
        );
        digest.update([0]);
        digest.update((contents.len() as u64).to_le_bytes());
        digest.update(contents);
    }
    println!(
        "cargo:rustc-env=ACDD_LANGUAGE_PROFILE_DIGEST={:x}",
        digest.finalize()
    );
}

fn manifest_declares_feature(manifest: &str, feature: &str) -> bool {
    let mut in_features = false;
    for line in manifest.lines() {
        let line = line.split('#').next().unwrap_or_default().trim();
        if line.starts_with('[') {
            in_features = line == "[features]";
            continue;
        }
        if in_features
            && line
                .split_once('=')
                .is_some_and(|(key, _)| key.trim().trim_matches('"') == feature)
        {
            return true;
        }
    }
    false
}
