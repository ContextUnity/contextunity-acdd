use super::types::{ComputedKey, TypeTarget};
use crate::semantic::types::primitives::SourcePosition;
use hashbrown::HashMap;

#[test]
fn uncertain_field_writes_invalidate_declared_summary() {
    let known = TypeTarget::Builtin("str".into());
    assert!(matches!(
        known.merge(&TypeTarget::Unknown),
        TypeTarget::Unknown
    ));
    assert!(matches!(
        known.merge(&TypeTarget::Builtin("int".into())),
        TypeTarget::Ambiguous
    ));
}

#[test]
fn computed_receiver_key_uses_borrowed_hash_lookup() {
    let source = String::from("owner");
    let position = SourcePosition { line: 7, column: 4 };
    let mut cache = HashMap::new();
    cache.insert(
        (source.as_str(), position, "Widget().first", "calls"),
        TypeTarget::Unknown,
    );
    let query = String::from("owner");
    assert_eq!(
        cache
            .get(&ComputedKey {
                source: &query,
                position,
                expression: "Widget().second",
                kind: "calls"
            })
            .map(std::mem::discriminant),
        None
    );
    assert_eq!(
        cache
            .get(&ComputedKey {
                source: &query,
                position,
                expression: "Widget().first",
                kind: "references"
            })
            .map(std::mem::discriminant),
        None
    );
    assert_eq!(
        cache
            .get(&ComputedKey {
                source: &query,
                expression: "Widget().first",
                kind: "calls",
                position
            })
            .map(std::mem::discriminant),
        Some(std::mem::discriminant(&TypeTarget::Unknown))
    );
    assert_eq!(
        cache
            .get(&ComputedKey {
                source: &query,
                expression: "Widget().first",
                kind: "calls",
                position: SourcePosition { line: 7, column: 5 }
            })
            .map(std::mem::discriminant),
        None
    );
}
