//! Shared Rust value-flow type primitives (references and wrapper/iterator builders).

use crate::linker::value_flow::types::{RustWrapperKind, TypeTarget};

pub(super) fn opt_wrap<'a>(ok: TypeTarget<'a>) -> TypeTarget<'a> {
    TypeTarget::RustWrapper {
        wrapper: RustWrapperKind::Option,
        ok: Box::new(ok),
        err: None,
    }
}

pub(super) fn iter_of<'a>(item: TypeTarget<'a>) -> TypeTarget<'a> {
    TypeTarget::RustIterator {
        item: Box::new(item),
    }
}

pub(in crate::linker) fn referent<'target, 'a>(
    target: &'target TypeTarget<'a>,
) -> (&'target TypeTarget<'a>, bool, bool) {
    let mut referent = target;
    let mut borrowed = false;
    let mut mutable = true;
    for _ in 0..8 {
        let TypeTarget::RustReference {
            mutable: reference_mutable,
            target,
        } = referent
        else {
            break;
        };
        borrowed = true;
        mutable &= *reference_mutable;
        referent = target;
    }
    (referent, borrowed, borrowed && mutable)
}

pub(super) fn reference<'a>(target: &TypeTarget<'a>, mutable: bool) -> TypeTarget<'a> {
    TypeTarget::RustReference {
        mutable,
        target: Box::new(target.clone()),
    }
}
