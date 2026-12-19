//! Writable places and lexically scoped binding sites behind `mutates` extraction.
//!
//! Each language profile declares its syntax as data ([`PlaceVocab`]); this module holds no
//! node-kind, field-name, operator or method-name literals. A written place is a root binding
//! occurrence plus ordered projections. Every extractor scope frame carries the binding sites it
//! introduces ([`FrameSites`]), read through the open frame stack ([`PlaceScopes`]). A write resolves its root to the nearest live site by
//! position, splices aliases by binding identity, and drops writes it cannot attribute.

use super::bindings::binding_names;
use super::syntax::{text, Syntax};
use std::collections::{HashMap, HashSet};

/// Path segment of an indexed element in a write path (`a.items[i].name` -> `a.items.[].name`).
pub(crate) const ELEMENT_SEGMENT: &str = "[]";

/// What a declared accessor method yields from its receiver place.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Accessor {
    /// An element of the receiver (`get_mut`).
    Element,
    /// An iterator over the receiver's elements, which is not a place itself (`iter_mut`).
    Iter,
    /// An entry of the receiver (`entry`).
    Entry,
    /// The value of an entry, stored when absent; it writes when called (`or_insert`).
    EntryValue,
    /// A borrow of the receiver itself (`as_mut`).
    Borrow,
    /// The receiver itself (`unwrap`).
    Pass,
    /// An iterator adapter yielding the same elements (`take`).
    Adapter,
    /// An iterator adapter pairing each element with an index at the first pattern position.
    Indexed,
}

/// A projection; the requirement segments are checked once the root binding is resolved.
#[derive(Clone, Debug, PartialEq)]
enum Seg {
    Field(String),
    Element,
    Entry,
    Iter,
    /// Requires an [`Seg::Entry`] and yields its value.
    EntryValue,
    /// Requires an iterator ([`Seg::Iter`] or [`Seg::Indexed`]) and keeps it.
    Adapter,
    /// Requires an [`Seg::Iter`] and yields an iterator of (index, element) pairs.
    Indexed,
    /// Requires an iterator and yields one of its items: an element, or a [`Seg::Pair`].
    Each,
    /// An (index, element) item of an [`Seg::Indexed`] iterator.
    Pair,
    /// Requires a [`Seg::Pair`] and yields its element.
    Second,
}

/// A root binding occurrence and the projections applied to it.
#[derive(Clone, Debug)]
pub(crate) struct Place {
    root: String,
    at: usize,
    segs: Vec<Seg>,
    /// Whether the expression borrows the place rather than copying or moving its value.
    borrowed: bool,
}

/// A recorded site: the stack depth of its frame, which outlives every alias naming the site.
#[derive(Clone, Copy, Debug, PartialEq)]
struct SiteId {
    frame: usize,
    index: usize,
}

#[derive(Clone, Debug)]
enum Origin {
    Param,
    /// Bound to a value that is not a place of another binding.
    Value,
    /// Bound to a copy or move of another binding's place: a write reaches no place of it.
    Owned,
    /// Bound to a place, with the identity its root resolved to where the alias was made.
    Alias(Place, Option<SiteId>),
}

#[derive(Debug)]
struct Site {
    from: usize,
    until: usize,
    origin: Origin,
    /// The declared type text of a parameter, which a closure parameter may restate.
    ty: Option<String>,
}

/// The binding sites one extractor scope frame introduces; they close with the frame.
#[derive(Debug)]
pub(crate) struct FrameSites {
    /// Id of the syntax node that opened the frame.
    root: usize,
    sites: HashMap<String, Vec<Site>>,
}

impl FrameSites {
    /// The sites of the frame `root` opens.
    pub(crate) fn new(root: Syntax<'_>) -> Self {
        let sites = HashMap::new();
        Self {
            root: root.id(),
            sites,
        }
    }
}

/// The open extractor scope frames, innermost last, read through the sites each one carries.
pub(crate) struct PlaceScopes<'s, F>(pub(crate) &'s mut [F]);

/// How far a binding reaches.
#[derive(Debug)]
pub(crate) enum Reach {
    /// To the end of the nearest enclosing node of one of these kinds, or of the tree.
    Enclosing(&'static [&'static str]),
    /// A reassignment: as far as the binding it rebinds reaches, else as [`Reach::Enclosing`].
    Rebinds(&'static [&'static str]),
    /// To the end of the node itself.
    Node,
    /// To the end of the first of these fields of the node.
    Field(&'static [&'static str]),
    /// To the end of the first of these fields found on the nearest ancestor that has one.
    Ancestor(&'static [&'static str]),
}

#[derive(Debug, PartialEq)]
pub(crate) enum Role {
    /// Parameters of a callable: writes through them are rendered as spelled.
    Param,
    Local,
    /// The name a declaration introduces into the scope enclosing the frame it opens.
    Declared,
    /// A loop pattern bound to the elements of the iterated place.
    Iteration,
}

/// A binding construct: the pattern fields it binds and the value field it binds them to. A
/// construct whose declared value field is absent (`a: T` without a value) binds nothing unless it
/// is `delayed`. A node may match several binders (a function's parameters and its own name).
#[derive(Debug)]
pub(crate) struct Binder {
    pub kind: &'static str,
    /// Restricts the binder to nodes whose parent has this kind.
    pub parent: Option<&'static str>,
    pub patterns: &'static [&'static str],
    pub value: Option<&'static str>,
    /// Takes `value` from the nearest enclosing node of this kind (the value a match arm matches).
    pub scrutinee: Option<&'static str>,
    pub reach: Reach,
    pub role: Role,
    /// Declares its names without a value too (`let a: T;`), as a binding assigned later.
    pub delayed: bool,
}

impl Binder {
    /// A binder of `patterns` to the `value` field; a parameter binder has no value.
    pub(crate) const fn new(
        kind: &'static str,
        (patterns, value): (&'static [&'static str], Option<&'static str>),
        reach: Reach,
        role: Role,
    ) -> Self {
        let (parent, scrutinee, delayed) = (None, None, false);
        Self {
            kind,
            parent,
            patterns,
            value,
            scrutinee,
            reach,
            role,
            delayed,
        }
    }

    pub(crate) const fn within(self, parent: &'static str) -> Self {
        Self {
            parent: Some(parent),
            ..self
        }
    }

    pub(crate) const fn matching(self, scrutinee: &'static str) -> Self {
        Self {
            scrutinee: Some(scrutinee),
            ..self
        }
    }

    pub(crate) const fn delayed(self) -> Self {
        Self {
            delayed: true,
            ..self
        }
    }
}

/// Syntax a language contributes to place extraction.
#[derive(Debug)]
pub(crate) struct PlaceVocab {
    pub members: &'static [&'static str],
    pub base_fields: &'static [&'static str],
    pub name_fields: &'static [&'static str],
    pub indexes: &'static [&'static str],
    /// Wrappers that denote the same place as their only child.
    pub transparent: &'static [&'static str],
    /// Comment kinds skipped when unwrapping a transparent wrapper to its operand.
    pub trivia: &'static [&'static str],
    /// Unary kinds whose `deref_ops` operator denotes the place its operand points at.
    pub derefs: &'static [&'static str],
    pub deref_ops: &'static [&'static str],
    pub roots: &'static [&'static str],
    /// Borrow expressions; a place only when `mutable_marker` is among their children.
    pub borrows: &'static [&'static str],
    pub mutable_marker: &'static str,
    pub calls: &'static [&'static str],
    pub callee_field: &'static str,
    /// Callee wrappers around the real callee (explicit generic arguments).
    pub callee_wrappers: &'static [&'static str],
    pub accessors: &'static [(&'static str, Accessor)],
    /// Whether binding a place expression aliases it (reference semantics) rather than copying or
    /// moving its value; borrows and accessor results alias either way.
    pub binds_by_reference: bool,
    /// Patterns that bind by reference whatever the value (`ref mut x`).
    pub ref_patterns: &'static [&'static str],
    /// Variant patterns with the field naming their variant (`Some(x)`): their only sub-pattern
    /// binds the payload of the optional reference an accessor yields.
    pub payloads: &'static [(&'static str, &'static str)],
    pub tuples: &'static [&'static str],
    /// Pattern lists whose items a binder binds as separate patterns (closure parameters).
    pub pattern_lists: &'static [&'static str],
    /// Methods yielding an owned copy of their receiver's place (`clone`).
    pub copiers: &'static [&'static str],
    /// Field naming the declared type of a parameter pattern.
    pub type_field: &'static str,
    pub binders: &'static [Binder],
}

impl PlaceVocab {
    /// No places: languages fill in the syntax they have (`..PlaceVocab::NONE`).
    pub(crate) const NONE: Self = Self {
        members: &[],
        base_fields: &[],
        name_fields: &[],
        indexes: &[],
        transparent: &[],
        trivia: &[],
        derefs: &[],
        deref_ops: &[],
        roots: &[],
        borrows: &[],
        mutable_marker: "",
        calls: &[],
        callee_field: "",
        callee_wrappers: &[],
        accessors: &[],
        binds_by_reference: false,
        ref_patterns: &[],
        payloads: &[],
        tuples: &[],
        pattern_lists: &[],
        copiers: &[],
        type_field: "",
        binders: &[],
    };

    fn member_parts<'t>(&self, node: Syntax<'t>) -> Option<(Syntax<'t>, Syntax<'t>)> {
        let find = |fields: &[&str]| fields.iter().find_map(|f| node.child_by_field_name(f));
        Some((find(self.base_fields)?, find(self.name_fields)?))
    }

    /// Receiver and method name of a method call.
    fn method_call<'t>(&self, node: Syntax<'t>, source: &'t str) -> Option<(Syntax<'t>, &'t str)> {
        if !self.calls.contains(&node.kind()) {
            return None;
        }
        let mut callee = node.child_by_field_name(self.callee_field)?;
        if self.callee_wrappers.contains(&callee.kind()) {
            callee = callee.child_by_field_name(self.callee_field)?;
        }
        let (receiver, name) = self
            .member_parts(callee)
            .filter(|_| self.members.contains(&callee.kind()))?;
        Some((receiver, text(name, source)))
    }

    fn accessor(&self, method: &str) -> Option<Accessor> {
        let found = self.accessors.iter().find(|(name, _)| *name == method);
        found.map(|&(_, accessor)| accessor)
    }

    /// The place a `&mut` borrow, an entry store (`or_insert`) or a call of one of `mutating`
    /// methods writes.
    pub(crate) fn mutated(
        &self,
        node: Syntax<'_>,
        source: &str,
        mutating: &[&str],
    ) -> Option<Place> {
        if self.borrows.contains(&node.kind()) {
            return self.place(node, source);
        }
        let (receiver, method) = self.method_call(node, source)?;
        if self.accessor(method) == Some(Accessor::EntryValue) {
            return self.place(node, source);
        }
        mutating
            .contains(&method)
            .then(|| self.place(receiver, source))?
    }

    /// The place a binder's value may alias for `pattern`, marked `borrowed` when it aliases
    /// whatever its root binds; an unmarked one (a reference moved on, possibly through iterator
    /// adapters) aliases only when its root resolves through an alias ([`PlaceScopes::origin`]).
    fn origin(
        &self,
        binder: &Binder,
        pattern: Syntax<'_>,
        value: Syntax<'_>,
        source: &str,
    ) -> Option<Place> {
        let mut place = self.place(value, source)?;
        match binder.role {
            Role::Local => {
                place.borrowed |=
                    self.binds_by_reference || self.ref_patterns.contains(&pattern.kind());
                // A pointee read (`*reference`) copies the value instead of moving the reference on.
                let moved = !self
                    .bare(value)
                    .is_some_and(|v| self.derefs.contains(&v.kind()))
                    && (place.segs.iter()).all(|s| matches!(s, Seg::Adapter | Seg::Indexed));
                (place.borrowed || moved).then_some(place)
            }
            // A loop binds the items of an iterator, or the elements of a borrowed collection.
            Role::Iteration => {
                let seg = match place.segs.last() {
                    _ if self.binds_by_reference => Seg::Element,
                    Some(Seg::Field(_) | Seg::Element) if place.borrowed => Seg::Element,
                    _ => Seg::Each,
                };
                place.segs.push(seg);
                place.borrowed = true;
                Some(place)
            }
            Role::Param | Role::Declared => None,
        }
    }

    /// The sub-patterns bound separately and the place each aliases: a loop's tuple pattern binds
    /// the element half of an (index, element) item at its second position.
    fn aliased<'t>(
        &self,
        pattern: Syntax<'t>,
        origin: Option<Place>,
        role: &Role,
    ) -> Vec<(Syntax<'t>, Option<Place>)> {
        let pairs = matches!(role, Role::Iteration)
            && self.tuples.contains(&pattern.kind())
            && pattern.named_child_count() >= 2;
        match origin {
            Some(mut place) if pairs => {
                place.segs.push(Seg::Second);
                let mut cursor = pattern.walk();
                let parts = pattern.named_children(&mut cursor).enumerate();
                parts
                    .map(|(index, part)| (part, (index == 1).then(|| place.clone())))
                    .collect()
            }
            origin => vec![(pattern, origin)],
        }
    }

    /// Whether `pattern` binds one name to the whole place it matches: a root or `ref` pattern,
    /// through pattern wrappers and at most one payload variant ([`PlaceVocab::payloads`]).
    fn binds_whole(&self, pattern: Syntax<'_>) -> bool {
        let whole = self.bare(pattern).and_then(|pattern| {
            let Some(&(_, variant)) = self.payloads.iter().find(|(k, _)| *k == pattern.kind())
            else {
                return Some(pattern);
            };
            let variant = pattern.child_by_field_name(variant).map(|v| v.id());
            let mut cursor = pattern.walk();
            let mut parts = pattern.named_children(&mut cursor);
            let mut parts = parts.by_ref().filter(|part| Some(part.id()) != variant);
            let only = parts.next().and_then(|p| self.bare(p));
            only.filter(|_| parts.next().is_none())
        });
        let kinds = [self.roots, self.ref_patterns];
        whole.is_some_and(|p| kinds.iter().any(|kinds| kinds.contains(&p.kind())))
    }

    /// `node` without the transparent wrappers around it.
    fn bare<'t>(&self, mut node: Syntax<'t>) -> Option<Syntax<'t>> {
        while self.transparent.contains(&node.kind()) {
            let mut cursor = node.walk();
            node = node.named_children(&mut cursor).find(|child| {
                !self.trivia.contains(&child.kind()) && child.kind() != self.mutable_marker
            })?;
        }
        Some(node)
    }

    /// The place `node` denotes, when it denotes one.
    pub(crate) fn place(&self, node: Syntax<'_>, source: &str) -> Option<Place> {
        let node = self.bare(node)?;
        let kind = node.kind();
        if self.derefs.contains(&kind) && self.deref_ops.contains(&node.child(0)?.kind()) {
            let place = self.place(node.named_child(0)?, source)?;
            return Some(Place {
                borrowed: false,
                ..place
            });
        }
        if self.roots.contains(&kind) {
            return Some(Place {
                root: text(node, source).to_owned(),
                at: node.start_byte(),
                segs: Vec::new(),
                borrowed: false,
            });
        }
        if self.borrows.contains(&kind) {
            let mut cursor = node.walk();
            let mutable = node
                .children(&mut cursor)
                .any(|child| child.kind() == self.mutable_marker);
            let inner = self
                .base_fields
                .iter()
                .find_map(|f| node.child_by_field_name(f));
            let place = mutable
                .then_some(inner)
                .flatten()
                .and_then(|inner| self.place(inner, source));
            return place.map(|place| Place {
                borrowed: true,
                ..place
            });
        }
        let (base, seg) = if self.indexes.contains(&kind) {
            (node.named_child(0)?, Seg::Element)
        } else if self.members.contains(&kind) {
            let (base, name) = self.member_parts(node)?;
            let name = text(name, source);
            if name.chars().all(|c| c.is_ascii_digit()) {
                return None;
            }
            (base, Seg::Field(name.to_owned()))
        } else {
            return self.accessor_result(node, source);
        };
        let mut place = self.place(base, source)?;
        place.segs.push(seg);
        place.borrowed = false;
        Some(place)
    }

    /// Whether `node` is a call of a copying method on a place.
    fn copy_of_place(&self, node: Syntax<'_>, source: &str) -> bool {
        self.method_call(node, source)
            .is_some_and(|(receiver, method)| {
                self.copiers.contains(&method)
                    && (self.place(receiver, source).is_some()
                        || self.copy_of_place(receiver, source))
            })
    }

    /// The place a declared accessor call yields.
    fn accessor_result(&self, node: Syntax<'_>, source: &str) -> Option<Place> {
        let (receiver, method) = self.method_call(node, source)?;
        let accessor = self.accessor(method)?;
        let mut place = self.place(receiver, source)?;
        let seg = match accessor {
            Accessor::Element => Seg::Element,
            Accessor::Iter => Seg::Iter,
            Accessor::Entry => Seg::Entry,
            Accessor::EntryValue => Seg::EntryValue,
            Accessor::Adapter => Seg::Adapter,
            Accessor::Indexed => Seg::Indexed,
            Accessor::Borrow | Accessor::Pass => {
                place.borrowed |= accessor == Accessor::Borrow;
                return Some(place);
            }
        };
        place.borrowed |= !matches!(seg, Seg::Adapter | Seg::Indexed);
        place.segs.push(seg);
        Some(place)
    }
}

impl Reach {
    /// The end of the reach of `node`, whose traversal `ancestors` run from the tree root.
    fn end(&self, node: Syntax<'_>, ancestors: &[Syntax<'_>]) -> usize {
        let field_end = |node: Syntax<'_>, fields: &[&str]| {
            let field = fields.iter().find_map(|f| node.child_by_field_name(f));
            field.map(|field| field.end_byte())
        };
        match *self {
            Self::Node => Some(node.end_byte()),
            Self::Field(fields) => field_end(node, fields),
            Self::Ancestor(fields) => ancestors
                .iter()
                .rev()
                .find_map(|parent| field_end(*parent, fields)),
            Self::Enclosing(kinds) | Self::Rebinds(kinds) => ancestors
                .iter()
                .rev()
                .find(|parent| kinds.contains(&parent.kind()))
                .or(ancestors.first())
                .map(|parent| parent.end_byte()),
        }
        .unwrap_or(node.end_byte())
    }
}

/// Moves `segs` onto the resolved projections, checking each requirement segment. Items of a
/// collection reached through an alias are elements of the place it borrows.
fn project(mut resolved: Vec<Seg>, segs: Vec<Seg>, aliased: bool) -> Option<Vec<Seg>> {
    for seg in segs {
        let yields = match (&seg, resolved.last()) {
            (Seg::Adapter, Some(Seg::Iter | Seg::Indexed)) => continue,
            (Seg::Each, Some(Seg::Field(_) | Seg::Element)) if aliased => {
                resolved.push(Seg::Element);
                continue;
            }
            (Seg::EntryValue, Some(Seg::Entry))
            | (Seg::Each, Some(Seg::Iter))
            | (Seg::Second, Some(Seg::Pair)) => Seg::Element,
            (Seg::Indexed, Some(Seg::Iter)) => Seg::Indexed,
            (Seg::Each, Some(Seg::Indexed)) => Seg::Pair,
            (Seg::Field(_) | Seg::Element | Seg::Entry | Seg::Iter, _) => {
                resolved.push(seg);
                continue;
            }
            _ => return None,
        };
        resolved.pop();
        resolved.push(yields);
    }
    Some(resolved)
}

impl<F: AsRef<FrameSites> + AsMut<FrameSites>> PlaceScopes<'_, F> {
    fn frames(&self) -> impl DoubleEndedIterator<Item = &FrameSites> + ExactSizeIterator {
        self.0.iter().map(AsRef::as_ref)
    }

    /// The nearest live site of `name` at byte `at`, searching enclosing frames outward.
    fn lookup(&self, name: &str, at: usize) -> Option<(SiteId, &Site)> {
        self.frames().enumerate().rev().find_map(|(frame, sites)| {
            let sites = sites.sites.get(name)?;
            let index = sites.iter().rposition(|s| s.from <= at && at < s.until)?;
            Some((SiteId { frame, index }, &sites[index]))
        })
    }

    fn site(&self, name: &str, id: SiteId) -> Option<&Site> {
        let frame = self.0.get(id.frame)?.as_ref();
        frame.sites.get(name)?.get(id.index)
    }

    /// Records the binding sites every binder matching `node` introduces.
    pub(crate) fn record(
        &mut self,
        vocab: &PlaceVocab,
        syntax: Option<&crate::languages::types::CompiledSyntaxGrammar>,
        (node, ancestors): (Syntax<'_>, &[Syntax<'_>]),
        source: &str,
    ) {
        let parent = ancestors.last().map(|parent| parent.kind());
        for binder in vocab
            .binders
            .iter()
            .filter(|b| b.kind == node.kind() && b.parent.is_none_or(|kind| parent == Some(kind)))
        {
            let holder = binder.scrutinee.map_or(Some(node), |kind| {
                ancestors.iter().rev().find(|a| a.kind() == kind).copied()
            });
            let value = binder.value.map(|f| holder?.child_by_field_name(f));
            if binder.delayed || value.is_none_or(|value| value.is_some()) {
                self.bind(
                    vocab,
                    syntax,
                    binder,
                    (node, ancestors),
                    (value.flatten(), source),
                );
            }
        }
    }

    /// Records the sites of one binder: a declared name belongs to the frame enclosing the frame
    /// its declaration opens, everything else to the innermost frame.
    fn bind(
        &mut self,
        vocab: &PlaceVocab,
        syntax: Option<&crate::languages::types::CompiledSyntaxGrammar>,
        binder: &Binder,
        (node, ancestors): (Syntax<'_>, &[Syntax<'_>]),
        (value, source): (Option<Syntax<'_>>, &str),
    ) {
        let opened = self.frames().last().is_some_and(|f| f.root == node.id());
        let depth = self.0.len() - usize::from(opened && binder.role == Role::Declared);
        let patterns = binder
            .patterns
            .iter()
            .filter_map(|f| node.child_by_field_name(f));
        let patterns = patterns.flat_map(|pattern| {
            let mut cursor = pattern.walk();
            match vocab.pattern_lists.contains(&pattern.kind()) {
                true => pattern.named_children(&mut cursor).collect(),
                false => vec![pattern],
            }
        });
        for pattern in patterns {
            let origin = value.and_then(|value| vocab.origin(binder, pattern, value, source));
            let from = value.map_or(pattern.start_byte(), |value| value.end_byte());
            for (part, alias) in vocab.aliased(pattern, origin, &binder.role) {
                let mut names = HashSet::new();
                binding_names(part, source, syntax, &mut names);
                if vocab.roots.contains(&part.kind()) {
                    names.insert(text(part, source));
                }
                let single = names.len() == 1 && vocab.binds_whole(part);
                // A local bound to a place it does not alias holds a copy or a move of it.
                let copies = single
                    && binder.role == Role::Local
                    && value.is_some_and(|value| {
                        vocab.place(value, source).is_some() || vocab.copy_of_place(value, source)
                    });
                let origin = match self.origin(&binder.role, alias.filter(|_| single)) {
                    Origin::Value if copies => Origin::Owned,
                    origin => origin,
                };
                let ty = (names.len() == 1)
                    .then(|| part.child_by_field_name(vocab.type_field))
                    .flatten()
                    .map(|ty| text(ty, source).to_owned());
                for name in names {
                    let until = self.until(binder, name, (node, ancestors));
                    let at = node.start_byte();
                    let origin = self.restating(&binder.role, (name, ty.as_ref(), at), &origin);
                    let Some(frame) = depth.checked_sub(1).and_then(|i| self.0.get_mut(i)) else {
                        return;
                    };
                    let site = Site {
                        from,
                        until,
                        origin,
                        ty: ty.clone(),
                    };
                    frame
                        .as_mut()
                        .sites
                        .entry(name.to_owned())
                        .or_default()
                        .push(site);
                }
            }
        }
    }

    /// `origin`, except that a closure parameter restating the type of the parameter it shadows
    /// is that parameter's own binding.
    fn restating(
        &self,
        role: &Role,
        (name, ty, at): (&str, Option<&String>, usize),
        origin: &Origin,
    ) -> Origin {
        let outer = || self.lookup(name, at).map(|(_, outer)| outer);
        let restated = *role == Role::Local
            && ty.is_some()
            && outer().is_some_and(|o| matches!(o.origin, Origin::Param) && o.ty.as_ref() == ty);
        if restated {
            Origin::Param
        } else {
            origin.clone()
        }
    }

    /// The origin of a binding to `alias`: a value that resolves to no place here (an owned
    /// collection iterated without an iterator) binds an opaque value, and an unborrowed one
    /// aliases only a reference it moves on.
    fn origin(&self, role: &Role, alias: Option<Place>) -> Origin {
        let alias = alias.filter(|place| {
            let found = || self.lookup(&place.root, place.at);
            let moved = || found().is_some_and(|(_, s)| matches!(s.origin, Origin::Alias(..)));
            (place.borrowed || moved()) && self.resolve(place.clone()).is_some()
        });
        match (role, alias) {
            (Role::Param, _) => Origin::Param,
            (_, Some(place)) => {
                let target = self.lookup(&place.root, place.at).map(|(id, _)| id);
                Origin::Alias(place, target)
            }
            _ => Origin::Value,
        }
    }

    /// Where a site `binder` records for `name` stops reaching: a reassignment reaches as far as
    /// the binding it rebinds.
    fn until(
        &self,
        binder: &Binder,
        name: &str,
        (node, ancestors): (Syntax<'_>, &[Syntax<'_>]),
    ) -> usize {
        let rebound = match binder.reach {
            Reach::Rebinds(_) => self.lookup(name, node.start_byte()),
            _ => None,
        };
        rebound.map_or_else(|| binder.reach.end(node, ancestors), |(_, site)| site.until)
    }

    /// Resolves `place` through the alias chain of its root to the place it denotes, or `None`
    /// when the write cannot be attributed to the binding it names.
    fn resolve(&self, place: Place) -> Option<Place> {
        let (at, mut root, mut segs) = (place.at, place.root, place.segs);
        let mut found = self.lookup(&root, at);
        let mut spliced = false;
        while let Some((
            _,
            Site {
                origin: Origin::Alias(target, target_id),
                ..
            },
        )) = found
        {
            let mut joined = target.segs.clone();
            joined.extend(segs);
            (root, segs, spliced) = (target.root.clone(), joined, true);
            found = target_id.and_then(|id| Some((id, self.site(&root, id)?)));
            // Each hop reaches a site recorded strictly earlier, so the chain ends.
        }
        let id = found.map(|(id, _)| id);
        // The linker resolves the rendered root name at the write position: it must bind there to
        // the same declaration the alias was made from.
        if spliced && self.lookup(&root, at).map(|(id, _)| id) != id {
            return None;
        }
        if found.is_some_and(|(_, site)| matches!(site.origin, Origin::Owned)) {
            return None;
        }
        if found.is_some_and(|(_, site)| matches!(site.origin, Origin::Value)) {
            let shadows_param = self.frames().any(|frame| {
                frame
                    .sites
                    .get(&root)
                    .is_some_and(|sites| sites.iter().any(|s| matches!(s.origin, Origin::Param)))
            });
            if shadows_param {
                return None;
            }
        }
        Some(Place {
            root,
            at,
            segs: project(Vec::new(), segs, spliced)?,
            borrowed: false,
        })
    }

    /// The member path a write to `place` mutates (`a.items.[].name`), or `None` when the write
    /// reaches no field or cannot be attributed to the binding it names.
    pub(crate) fn path(&self, place: Place) -> Option<String> {
        let mut place = self.resolve(place)?;
        while matches!(place.segs.last(), Some(Seg::Element | Seg::Entry)) {
            place.segs.pop();
        }
        if place.segs.is_empty() {
            return None;
        }
        for seg in &place.segs {
            place.root.push('.');
            place.root.push_str(match seg {
                Seg::Field(name) => name,
                Seg::Element => ELEMENT_SEGMENT,
                _ => return None,
            });
        }
        Some(place.root)
    }
}
