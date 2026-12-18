//! `acdd reload` executable matching across symlink aliases, retained hardlinks, and device boundaries.

use contextunity_acdd::cli::reload::test_support::darwin_executable_matches;
use std::os::unix::fs::symlink;
use std::path::Path;

#[test]
fn executable_matches_resolves_symlink_aliases() {
    // Without a device, the Darwin matcher reduces to the direct executable-or-canonical-alias match.
    let executable_matches = |proc_path: &Path, executable: &Path, canonical: &Path| {
        darwin_executable_matches(Some(proc_path), proc_path, executable, canonical, None)
    };
    let temp = acdd_core::fs::temp::ScopedTempDir::create("acdd_reload_exe").unwrap();
    let base = temp.path().canonicalize().unwrap();
    let real_dir = base.join("private_var/bin");
    let alias_dir = base.join("var_bin");
    std::fs::create_dir_all(&real_dir).unwrap();
    let real_bin = real_dir.join("acdd");
    std::fs::write(&real_bin, b"").unwrap();
    symlink(&real_dir, &alias_dir).unwrap();

    let alias_bin = alias_dir.join("acdd");
    let canonical = acdd_core::fs::path_identity::resolve_path_with_existing_prefix(&alias_bin);
    assert!(executable_matches(&real_bin, &alias_bin, &canonical));
    assert!(!executable_matches(
        &base.join("other/acdd"),
        &alias_bin,
        &canonical
    ));

    let retained_link = base.join("retained-installed-image");
    std::fs::hard_link(&real_bin, &retained_link).unwrap();
    let foreign_bin = real_dir.join("acdd (deleted)");
    std::fs::write(&foreign_bin, b"").unwrap();
    let device = {
        use std::os::unix::fs::MetadataExt;
        Some(std::fs::metadata(&canonical).unwrap().dev())
    };
    assert!(darwin_executable_matches(
        Some(&real_bin),
        &foreign_bin,
        &alias_bin,
        &canonical,
        device
    ));
    assert!(darwin_executable_matches(
        None, &alias_bin, &alias_bin, &canonical, device
    ));
    assert!(!darwin_executable_matches(
        None,
        &foreign_bin,
        &alias_bin,
        &canonical,
        device
    ));
    assert!(darwin_executable_matches(
        Some(&retained_link),
        &alias_bin,
        &alias_bin,
        &canonical,
        device
    ));
    assert!(!darwin_executable_matches(
        Some(&retained_link),
        &retained_link,
        &alias_bin,
        &canonical,
        device
    ));
    assert!(!darwin_executable_matches(
        Some(&retained_link),
        &alias_bin,
        &alias_bin,
        &canonical,
        device.map(|id| id.wrapping_add(1))
    ));
}
