//! Identity of module exports: package scope, crate identifier, and module tail, from manifest
//! facts and the profiles' declared root files.
use super::emit::ModuleExport;
use crate::languages::dependency_registry::DependencyRegistry;
use crate::languages::types::{is_root_file, root_file_stems};

pub(super) fn pkg_scope_for_path(path: &str, dep_registry: Option<&DependencyRegistry>) -> String {
    if let Some((_, scope, _)) = dep_registry.and_then(|reg| reg.package_for_file(path)) {
        return scope.to_owned();
    }
    path.split_once("/src/")
        .map_or_else(String::new, |(prefix, _)| prefix.to_owned())
}

fn module_tail_name<'a>(qualname: &'a str, root_stems: &[&str]) -> &'a str {
    qualname
        .rsplit('.')
        .find(|s| !root_stems.contains(s))
        .unwrap_or("")
}

fn crate_ident_for_lib(path: &str, dep_registry: Option<&DependencyRegistry>) -> Option<String> {
    if !is_root_file(path, true) {
        return None;
    }
    if let Some((_, _, Some(name))) = dep_registry.and_then(|reg| reg.package_for_file(path)) {
        return Some(name.to_owned());
    }
    let (dir, _) = path.rsplit_once('/')?;
    dir.strip_suffix("/src")
        .and_then(|prefix| prefix.rsplit('/').next())
        .map(|s| s.replace('-', "_"))
}

pub(super) struct ExportMeta<'a> {
    pub(super) mod_tail: &'a str,
    pub(super) crate_ident: Option<String>,
    pub(super) pkg_scope: String,
    pub(super) exp_dir: &'a str,
    pub(super) is_crate_root: bool,
    pub(super) is_dir_root_mod: bool,
}

pub(super) fn export_metas<'a>(
    exports: &'a [ModuleExport],
    dep_registry: Option<&DependencyRegistry>,
) -> Vec<ExportMeta<'a>> {
    let root_stems = root_file_stems();
    exports
        .iter()
        .map(|exp| {
            let is_crate_root = is_root_file(&exp.mod_path, true);
            ExportMeta {
                mod_tail: if is_crate_root {
                    ""
                } else {
                    module_tail_name(&exp.module_qualname, &root_stems)
                },
                crate_ident: crate_ident_for_lib(&exp.mod_path, dep_registry),
                pkg_scope: pkg_scope_for_path(&exp.mod_path, dep_registry),
                exp_dir: exp.mod_path.rsplit_once('/').map_or("", |(d, _)| d),
                is_crate_root,
                is_dir_root_mod: is_root_file(&exp.mod_path, false),
            }
        })
        .collect()
}
