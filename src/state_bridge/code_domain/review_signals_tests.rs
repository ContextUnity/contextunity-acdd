use super::review_signals::display_git_path;

#[test]
fn display_git_path_preserves_utf8_and_escapes_invalid_bytes() {
    for (raw, expected) in [
        (b"tests/a.rs".as_slice(), "tests/a.rs"),
        (b"tests/trailing .rs", "tests/trailing .rs"),
        (b"tests/trailing\r.rs", "tests/trailing\r.rs"),
        ("tests/таб\ttest.rs".as_bytes(), "tests/таб\ttest.rs"),
        (b"tests/raw_\xff_test.rs", "tests/raw_\\xff_test.rs"),
        (
            "tests/raw_\u{fffd}_test.rs".as_bytes(),
            "tests/raw_\u{fffd}_test.rs",
        ),
        (b"tests/raw_\\xff_test.rs", "tests/raw_\\\\xff_test.rs"),
    ] {
        assert_eq!(display_git_path(raw), expected);
    }
}
