//! Configured return-type projection (hierarchy policies, applied and named returns).

use super::context::{languages, Context, Node, TypeTarget};
use crate::languages::profile::ProfileLinker;
use crate::languages::types::syntax_for_language;

pub(super) struct ReturnProjection<'p, 'a> {
    pub(super) owner: &'a Node,
    pub(super) pack: Option<&'p str>,
    pub(super) receiver: Option<&'p TypeTarget<'a>>,
    pub(super) origin: &'p TypeTarget<'a>,
    pub(super) import_line: usize,
    pub(super) is_dom_pack: bool,
}

impl<'a> Context<'a> {
    pub(super) fn project_hierarchy_policy_with_origin(
        &self,
        owner: &'a Node,
        receiver: &TypeTarget<'a>,
        pack: &str,
        policy: &languages::manifests::ReturnPolicy,
        import_line: usize,
        origin: &TypeTarget<'a>,
    ) -> Option<TypeTarget<'a>> {
        use languages::manifests::{syntax::ReturnTypeSpec, ReturnPolicy};
        match policy {
            ReturnPolicy::SelfReceiver => Some(receiver.clone()),
            ReturnPolicy::Receiver { base } => {
                let compiled = self
                    .lookup_path(&owner.path)
                    .and_then(|path_id| self.hierarchy_return_specs.get(&path_id))
                    .and_then(|specs| specs.get(base));
                let parsed;
                let spec = match compiled {
                    Some(spec) => spec,
                    None => {
                        parsed = ReturnTypeSpec::parse(base).ok()?; // allow-discard: unparseable return spec returns None
                        &parsed
                    }
                };
                let ctx = ReturnProjection {
                    owner,
                    pack: Some(pack),
                    receiver: Some(receiver),
                    origin,
                    import_line,
                    is_dom_pack: false,
                };
                let target = self.project_return_node(spec.compiled(), &ctx, 0);
                (!matches!(target, TypeTarget::Unknown)).then_some(target)
            }
        }
    }

    pub(super) fn project_return_node(
        &self,
        node: &languages::manifests::syntax::ReturnTypeNode,
        ctx: &ReturnProjection<'_, 'a>,
        depth: usize,
    ) -> TypeTarget<'a> {
        use languages::manifests::syntax::ReturnTypeNode;
        if depth >= 8 {
            return TypeTarget::Unknown;
        }
        match node {
            ReturnTypeNode::SelfReceiver => ctx.receiver.cloned().unwrap_or(TypeTarget::Unknown),
            ReturnTypeNode::Unknown => TypeTarget::Unknown,
            ReturnTypeNode::Reference { mutable, inner } => {
                let projected = self.project_return_node(inner, ctx, depth + 1);
                match languages::by_id(ctx.owner.language.as_str()) {
                    Some(profile) => profile.linker().project_reference(projected, *mutable),
                    None => projected,
                }
            }
            ReturnTypeNode::Tuple(items) => {
                let projected: Vec<_> = items
                    .iter()
                    .map(|item| self.project_return_node(item, ctx, depth + 1))
                    .collect();
                match languages::by_id(ctx.owner.language.as_str()) {
                    Some(profile) => profile.linker().project_tuple(projected),
                    None => TypeTarget::Tuple(projected),
                }
            }
            ReturnTypeNode::Applied { base, args } => {
                self.project_applied_return(base, args, ctx, depth)
            }
            ReturnTypeNode::Named(name) => {
                if name == "Item" {
                    return match ctx.receiver {
                        Some(TypeTarget::Collection { item, .. }) => (**item).clone(),
                        Some(TypeTarget::ConfiguredReceiver {
                            fallback: Some(fallback),
                            ..
                        }) => match fallback.as_ref() {
                            TypeTarget::Collection { item, .. } => (**item).clone(),
                            _ => TypeTarget::Unknown,
                        },
                        Some(target) => languages::by_id(ctx.owner.language.as_str())
                            .and_then(|profile| profile.linker().collection_item(target))
                            .unwrap_or(TypeTarget::Unknown),
                        _ => TypeTarget::Unknown,
                    };
                }
                self.project_named_return(name, ctx)
                    .unwrap_or(TypeTarget::Unknown)
            }
        }
    }

    pub(super) fn project_applied_return(
        &self,
        constructor: &str,
        args: &[languages::manifests::syntax::ReturnTypeNode],
        ctx: &ReturnProjection<'_, 'a>,
        depth: usize,
    ) -> TypeTarget<'a> {
        let short = syntax_for_language(ctx.owner.language.as_str()).last(constructor);
        let first = args
            .first()
            .map(|arg| self.project_return_node(arg, ctx, depth + 1))
            .unwrap_or(TypeTarget::Unknown);
        let linker = languages::by_id(ctx.owner.language.as_str()).map(|profile| profile.linker());
        if let Some(target) = linker.and_then(|linker| {
            linker.project_applied_return(short, &first, &mut || {
                args.get(1)
                    .map(|arg| self.project_return_node(arg, ctx, depth + 1))
            })
        }) {
            return target;
        }
        match short {
            "Promise" => TypeTarget::Promise(Box::new(first)),
            "Option" | "Result" => first,
            "Iterator" => TypeTarget::collection(constructor, first),
            "QuerySet" => {
                if let Some(TypeTarget::ConfiguredReceiver {
                    authority,
                    origin,
                    evidence,
                    ..
                }) = self.project_named_return(constructor, ctx)
                {
                    let fallback = (!matches!(first, TypeTarget::Unknown))
                        .then(|| Box::new(TypeTarget::collection(constructor, first)));
                    TypeTarget::ConfiguredReceiver {
                        authority,
                        origin,
                        fallback,
                        evidence,
                    }
                } else {
                    TypeTarget::collection(constructor, first)
                }
            }
            _ if TypeTarget::sequence_base(short, linker) => {
                TypeTarget::collection(constructor, first)
            }
            _ => self
                .project_named_return(constructor, ctx)
                .unwrap_or(TypeTarget::Unknown),
        }
    }

    pub(super) fn project_named_return(
        &self,
        name: &str,
        ctx: &ReturnProjection<'_, 'a>,
    ) -> Option<TypeTarget<'a>> {
        if ctx.is_dom_pack {
            return Some(TypeTarget::Builtin(name.to_owned()));
        }
        if let Some((pack, rule_id, nominal)) = self.receiver_rule_with_meta(&ctx.owner.path, name)
        {
            if pack == "web" {
                return Some(TypeTarget::Builtin(name.to_owned()));
            }
            return Some(TypeTarget::ConfiguredReceiver {
                authority: std::sync::Arc::new(
                    super::super::value_flow::ConfiguredReceiverAuthority::Nominal {
                        pack: pack.to_owned(),
                        rule_id: rule_id.to_owned(),
                        receiver: std::sync::Arc::new(
                            super::super::value_flow::ConfiguredNominalReceiver {
                                rule: nominal.clone(),
                            },
                        ),
                    },
                ),
                origin: Box::new(ctx.origin.clone()),
                fallback: None,
                evidence: format!("{}:{}", self.dependencies.digest(), ctx.owner.path),
            });
        }
        if let Some(result) = languages::by_id(ctx.owner.language.as_str()).and_then(|profile| {
            profile
                .linker()
                .special_named_return(name, ctx.import_line, &|| {
                    ctx.pack.is_some_and(|pack| {
                        self.lookup_path(&ctx.owner.path)
                            .zip(self.lookup_symbol(pack))
                            .zip(self.lookup_symbol(name))
                            .and_then(|((path_id, pack_id), base_id)| {
                                self.hierarchy_results
                                    .get(&path_id)?
                                    .get(&(pack_id, base_id))
                            })
                            .is_some()
                            || self
                                .dependencies
                                .class_hierarchy_authority_for_path(
                                    &ctx.owner.path,
                                    name,
                                    Some(pack),
                                )
                                .is_some()
                    })
                })
        }) {
            return result;
        }
        if let Some(pack) = ctx.pack {
            let authority = self
                .lookup_path(&ctx.owner.path)
                .zip(self.lookup_symbol(pack))
                .zip(self.lookup_symbol(name))
                .and_then(|((path_id, pack_id), base_id)| {
                    self.hierarchy_results
                        .get(&path_id)?
                        .get(&(pack_id, base_id))
                        .cloned()
                })
                .or_else(|| {
                    self.dependencies
                        .class_hierarchy_authority_for_path(&ctx.owner.path, name, Some(pack))
                        .map(|(resolved_pack, rule)| {
                            std::sync::Arc::new(
                                super::super::value_flow::ConfiguredReceiverAuthority::Hierarchy {
                                    pack: resolved_pack.to_owned(),
                                    rule: std::sync::Arc::new(rule.clone()),
                                },
                            )
                        })
                })?;
            return Some(TypeTarget::ConfiguredReceiver {
                authority,
                origin: Box::new(ctx.origin.clone()),
                fallback: None,
                evidence: format!(
                    "{}:{}:{}:{}",
                    self.dependencies.digest(),
                    ctx.owner.path,
                    pack,
                    match ctx.receiver {
                        Some(TypeTarget::Local(class)) => class.id.as_str(),
                        Some(TypeTarget::ConfiguredReceiver { evidence, .. }) => evidence.as_str(),
                        _ => "",
                    }
                ),
            });
        }
        if languages::by_id(ctx.owner.language.as_str())
            .is_some_and(|profile| profile.builtin_type(name))
        {
            return Some(TypeTarget::Builtin(name.to_owned()));
        }
        None
    }
}
