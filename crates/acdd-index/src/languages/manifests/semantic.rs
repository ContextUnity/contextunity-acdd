pub use super::activation::{
    ActivationCondition, ActivationMatch, FileActivationSignals, SyntaxActivationKeys,
};
use super::projections::{Api, AttachmentSource, EndpointAttachment, Slot};
use crate::models::tags::LanguageId;
use anyhow::{ensure, Context, Result};
use serde::{Deserialize, Serialize};

pub(crate) mod proofs;
pub(crate) mod rule_operations;
pub(crate) mod syntax_execution;

/// Semantic rule definition loaded from a framework manifest.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SemanticRule {
    /// Rule identifier.
    pub id: String,
    /// Semantic namespace.
    pub namespace: String,
    /// Semantic scope.
    pub scope: SemanticScope,
    /// Activation conditions.
    #[serde(default)]
    pub activation: Vec<ActivationCondition>,
    /// Semantic operation performed by this rule.
    pub operation: SemanticOperation,
}

/// Scope of a semantic rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SemanticScope {
    /// Project-wide scope.
    Project,
}

/// Callee specification for semantic rules.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SemanticCallee {
    Imported { module: String, export: String },
}

pub(crate) use crate::semantic::{SemanticRelation, SemanticTarget};

/// Semantic operation variants for framework rules.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case", deny_unknown_fields)]
pub enum SemanticOperation {
    SymbolAttachment {
        language: String,
        callee: Api,
        source: AttachmentSource,
        target: Slot,
        relation: SemanticRelation,
    },
    EndpointProjection {
        language: String,
        callee: Api,
        attachment: EndpointAttachment,
        url_keyword: String,
        method_keyword: String,
        default_method: String,
    },
    CallToFile {
        language: String,
        callee: SemanticCallee,
        argument: usize,
        #[serde(
            deserialize_with = "file_call_target",
            serialize_with = "serialize_call_target"
        )]
        target: SemanticTarget,
        relation: SemanticRelation,
    },
    CallToSymbol {
        language: String,
        callee: SemanticCallee,
        argument: usize,
        #[serde(
            deserialize_with = "symbol_call_target",
            serialize_with = "serialize_call_target"
        )]
        target: SemanticTarget,
        relation: SemanticRelation,
    },
    ClassAttributeToFile {
        language: String,
        attribute: String,
        #[serde(deserialize_with = "file_attribute_target")]
        target: SemanticTarget,
        relation: SemanticRelation,
    },
    ClassAttributeToSymbol {
        language: String,
        attribute: String,
        #[serde(deserialize_with = "symbol_attribute_target")]
        target: SemanticTarget,
        relation: SemanticRelation,
    },
    ClassAttributeToTable {
        language: String,
        attribute: String,
        #[serde(default)]
        container: Option<String>,
        #[serde(default)]
        bases: Vec<String>,
    },
    ClassDefaultTable {
        language: String,
        bases: Vec<String>,
    },
    MacroTypeToTable {
        language: String,
        macro_path: String,
    },
}

macro_rules! target_decoder {
    ($name:ident, $variant:ident, $message:literal) => {
        fn $name<'de, D: serde::Deserializer<'de>>(
            deserializer: D,
        ) -> std::result::Result<SemanticTarget, D::Error> {
            let target = SemanticTarget::deserialize(deserializer)?;
            if !matches!(target, SemanticTarget::$variant { .. }) {
                return Err(serde::de::Error::custom($message));
            }
            Ok(target)
        }
    };
}

target_decoder!(
    file_call_target,
    ProjectPathSuffix,
    "call_to_file requires a project_path_suffix target"
);
target_decoder!(
    symbol_call_target,
    ImportedSymbol,
    "call_to_symbol requires an imported_symbol target"
);
target_decoder!(
    file_attribute_target,
    ProjectPathSuffix,
    "class_attribute_to_file requires a project_path_suffix target"
);
target_decoder!(
    symbol_attribute_target,
    PythonSymbol,
    "class_attribute_to_symbol requires a python_symbol target"
);

fn serialize_call_target<S: serde::Serializer>(
    target: &SemanticTarget,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    if matches!(target, SemanticTarget::PythonSymbol { .. }) {
        return Err(serde::ser::Error::custom(
            "call operations cannot target python_symbol",
        ));
    }
    target.serialize(serializer)
}

/// A literal path must already be normal; never repair an uncertain identity.
pub(crate) fn normal_relative_path(value: &str) -> bool {
    !value.is_empty()
        && value.split('/').all(|segment| {
            !segment.is_empty()
                && !matches!(segment, "." | "..")
                && !segment
                    .chars()
                    .any(|ch| ch.is_control() || matches!(ch, '\\' | ':' | '?' | '#'))
        })
}

fn identifier(value: &str) -> bool {
    let mut chars = value.chars();
    chars
        .next()
        .is_some_and(|ch| ch.is_ascii_alphabetic() || ch == '_')
        && chars.all(|ch| ch.is_ascii_alphanumeric() || ch == '_')
}

fn validate_prefix(prefix: &str) -> Result<()> {
    ensure!(
        prefix.strip_suffix('/').is_some_and(normal_relative_path),
        "target.prefix needs normal relative directory segments ending in /"
    );
    Ok(())
}

fn validate_class_attribute(
    to_file: bool,
    language: LanguageId,
    attribute: &str,
    target: &SemanticTarget,
    relation: &SemanticRelation,
) -> Result<()> {
    let kind = if to_file {
        "class_attribute_to_file"
    } else {
        "class_attribute_to_symbol"
    };
    ensure!(
        language == LanguageId::Python,
        "unsupported {kind} language {language}"
    );
    ensure!(identifier(attribute), "invalid class attribute");
    if to_file {
        ensure!(
            *relation == SemanticRelation::RendersTemplate,
            "class_attribute_to_file only supports renders_template"
        );
        let SemanticTarget::ProjectPathSuffix { prefix, language } = target else {
            anyhow::bail!("class_attribute_to_file requires project_path_suffix");
        };
        validate_prefix(prefix)?;
        ensure!(
            LanguageId::parse(language).context("unsupported manifest language")?
                == LanguageId::Html,
            "class_attribute_to_file requires html target language"
        );
    } else {
        ensure!(
            *relation == SemanticRelation::UsesModel,
            "class_attribute_to_symbol only supports uses_model"
        );
        let SemanticTarget::PythonSymbol { language } = target else {
            anyhow::bail!("class_attribute_to_symbol requires python_symbol");
        };
        ensure!(
            LanguageId::parse(language).context("unsupported manifest language")?
                == LanguageId::Python,
            "class_attribute_to_symbol requires python target language"
        );
    }
    Ok(())
}

impl SemanticRule {
    pub(crate) fn language(&self) -> &str {
        match &self.operation {
            SemanticOperation::SymbolAttachment { language, .. }
            | SemanticOperation::EndpointProjection { language, .. }
            | SemanticOperation::CallToFile { language, .. }
            | SemanticOperation::CallToSymbol { language, .. }
            | SemanticOperation::ClassAttributeToFile { language, .. }
            | SemanticOperation::ClassAttributeToSymbol { language, .. }
            | SemanticOperation::ClassAttributeToTable { language, .. }
            | SemanticOperation::ClassDefaultTable { language, .. }
            | SemanticOperation::MacroTypeToTable { language, .. } => language,
        }
    }

    pub(super) fn validate(&self) -> Result<()> {
        self.validate_fields()
            .with_context(|| format!("semantic rule {}", self.id))
    }

    fn validate_fields(&self) -> Result<()> {
        ensure!(!self.id.trim().is_empty(), "id must be nonempty");
        ensure!(
            !self.namespace.trim().is_empty(),
            "namespace must be nonempty"
        );
        ActivationCondition::validate_slice(&self.activation)?;
        match &self.operation {
            SemanticOperation::SymbolAttachment {
                language,
                callee,
                source,
                target,
                relation,
            } => {
                let lang = LanguageId::parse(language).context("unsupported manifest language")?;
                ensure!(
                    lang == LanguageId::Python
                        && matches!(callee, Api::Imported { .. } | Api::ConstructedMember { .. }),
                    "invalid symbol attachment API"
                );
                callee.validate(lang)?;
                target.validate(lang)?;
                ensure!(
                    !matches!(target, Slot::KeywordMember { .. }),
                    "attachment target must be direct"
                );
                ensure!(
                    matches!(
                        relation,
                        SemanticRelation::UsesModel | SemanticRelation::References
                    ),
                    "invalid attachment relation"
                );
                if let AttachmentSource::Argument { index } = source {
                    ensure!(
                        *index < 32
                            && *relation == SemanticRelation::References
                            && !matches!(target, Slot::Argument { index: other } if other == index),
                        "invalid attachment source"
                    );
                }
            }
            SemanticOperation::EndpointProjection {
                language,
                callee,
                attachment,
                url_keyword,
                method_keyword,
                default_method,
            } => {
                let lang = LanguageId::parse(language).context("unsupported manifest language")?;
                ensure!(
                    lang == LanguageId::Python
                        && matches!(callee, Api::Imported { .. })
                        && matches!(attachment.callee, Api::Imported { .. }),
                    "endpoint constructors must be imported Python APIs"
                );
                callee.validate(lang)?;
                attachment.callee.validate(lang)?;
                ensure!(
                    identifier(&attachment.keyword)
                        && identifier(url_keyword)
                        && identifier(method_keyword)
                        && url_keyword != method_keyword
                        && super::projections::method(default_method),
                    "invalid endpoint slots or default method"
                );
            }
            SemanticOperation::CallToFile {
                language,
                callee,
                target,
                relation,
                ..
            }
            | SemanticOperation::CallToSymbol {
                language,
                callee,
                target,
                relation,
                ..
            } => {
                let lang = LanguageId::parse(language).context("unsupported manifest language")?;
                ensure!(
                    lang == LanguageId::Python,
                    "unsupported call operation language {language}"
                );
                let SemanticCallee::Imported { module, export } = callee;
                ensure!(module.split('.').all(identifier), "invalid callee.module");
                ensure!(identifier(export), "invalid callee.export");
                match target {
                    SemanticTarget::ProjectPathSuffix { prefix, language } => {
                        ensure!(
                            *relation == SemanticRelation::RendersTemplate,
                            "call_to_file only supports renders_template"
                        );
                        validate_prefix(prefix)?;
                        ensure!(
                            LanguageId::parse(language).context("unsupported manifest language")?
                                == LanguageId::Html,
                            "unsupported call_to_file target language {language}"
                        );
                    }
                    SemanticTarget::ImportedSymbol { language } => {
                        ensure!(
                            *relation == SemanticRelation::InjectsDependency,
                            "call_to_symbol only supports injects_dependency"
                        );
                        ensure!(
                            LanguageId::parse(language).context("unsupported manifest language")?
                                == LanguageId::Python,
                            "unsupported call_to_symbol target language {language}"
                        );
                    }
                    SemanticTarget::PythonSymbol { .. } => {
                        anyhow::bail!("call operations cannot target python_symbol")
                    }
                }
            }
            SemanticOperation::ClassAttributeToFile {
                language,
                attribute,
                target,
                relation,
            }
            | SemanticOperation::ClassAttributeToSymbol {
                language,
                attribute,
                target,
                relation,
            } => {
                let to_file = matches!(
                    &self.operation,
                    SemanticOperation::ClassAttributeToFile { .. }
                );
                validate_class_attribute(
                    to_file,
                    LanguageId::parse(language).context("unsupported manifest language")?,
                    attribute,
                    target,
                    relation,
                )?;
            }
            SemanticOperation::ClassAttributeToTable {
                language,
                attribute,
                container,
                bases,
            } => {
                ensure!(
                    LanguageId::parse(language).context("unsupported manifest language")?
                        == LanguageId::Python
                        && !attribute.is_empty(),
                    "invalid class attribute table rule"
                );
                ensure!(
                    container.as_ref().is_none_or(|name| !name.is_empty()),
                    "empty container"
                );
                ensure!(
                    bases.iter().all(|base| !base.is_empty()),
                    "empty model base"
                );
            }
            SemanticOperation::ClassDefaultTable { language, bases } => {
                ensure!(
                    LanguageId::parse(language).context("unsupported manifest language")?
                        == LanguageId::Python
                        && !bases.is_empty()
                        && bases.iter().all(|base| !base.is_empty()),
                    "invalid class default table rule"
                );
            }
            SemanticOperation::MacroTypeToTable {
                language,
                macro_path,
            } => {
                ensure!(
                    LanguageId::parse(language).context("unsupported manifest language")?
                        == LanguageId::Rust
                        && !macro_path.is_empty()
                        && !macro_path.chars().any(char::is_whitespace),
                    "invalid macro type table rule"
                );
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use crate::languages::manifests::semantic::{normal_relative_path, SemanticRule};

    #[test]
    fn typed_symbol_operation_is_decoded_and_validated() {
        assert!(normal_relative_path("app/providers.py"));
        assert!(!normal_relative_path("app/../providers.py"));

        let rule: SemanticRule = serde_json::from_value(serde_json::json!({
            "id": "fastapi-dependency",
            "namespace": "fastapi",
            "scope": "project",
            "activation": [{"kind": "package", "name": "fastapi"}],
            "operation": {
                "kind": "call_to_symbol",
                "language": "python",
                "callee": {
                    "kind": "imported",
                    "module": "fastapi",
                    "export": "Depends"
                },
                "argument": 0,
                "target": {
                    "kind": "imported_symbol",
                    "language": "python"
                },
                "relation": "injects_dependency"
            }
        }))
        .expect("typed symbol operations must deserialize");

        SemanticRule::validate(&rule).unwrap();
        let encoded = serde_json::to_value(&rule).unwrap();
        assert_eq!(encoded["operation"]["kind"], "call_to_symbol");

        let mut invalid = encoded;
        invalid["operation"]["target"]["language"] = serde_json::json!("ruby");
        let invalid: SemanticRule = serde_json::from_value(invalid).unwrap();
        assert!(SemanticRule::validate(&invalid).is_err());

        let wrong_target = serde_json::json!({
            "id": "wrong-target",
            "namespace": "fastapi",
            "scope": "project",
            "operation": {
                "kind": "call_to_symbol",
                "language": "python",
                "callee": {"kind": "imported", "module": "fastapi", "export": "Depends"},
                "argument": 0,
                "target": {"kind": "project_path_suffix", "prefix": "templates/", "language": "html"},
                "relation": "injects_dependency"
            }
        });
        assert!(serde_json::from_value::<SemanticRule>(wrong_target).is_err());
    }

    #[test]
    fn class_attribute_operations_round_trip_and_reject_wrong_targets() {
        for operation in [
            serde_json::json!({
                "kind": "class_attribute_to_file",
                "language": "python",
                "attribute": "template_name",
                "target": {"kind": "project_path_suffix", "prefix": "templates/", "language": "html"},
                "relation": "renders_template"
            }),
            serde_json::json!({
                "kind": "class_attribute_to_symbol",
                "language": "python",
                "attribute": "model",
                "target": {"kind": "python_symbol", "language": "python"},
                "relation": "uses_model"
            }),
        ] {
            let value = serde_json::json!({
                "id": "django-class-attribute",
                "namespace": "django",
                "scope": "project",
                "activation": [{"kind": "package", "name": "django"}],
                "operation": operation.clone()
            });
            let rule: SemanticRule = serde_json::from_value(value).unwrap();
            SemanticRule::validate(&rule).unwrap();
            let encoded = serde_json::to_value(&rule).unwrap();
            assert_eq!(encoded["operation"], operation);
        }

        let wrong_target = serde_json::json!({
            "id": "django-class-attribute",
            "namespace": "django",
            "scope": "project",
            "operation": {
                "kind": "class_attribute_to_symbol",
                "language": "python",
                "attribute": "model",
                "target": {"kind": "project_path_suffix", "prefix": "templates/", "language": "html"},
                "relation": "uses_model"
            }
        });
        assert!(serde_json::from_value::<SemanticRule>(wrong_target).is_err());

        let wrong_attribute = serde_json::json!({
            "id": "django-class-attribute",
            "namespace": "django",
            "scope": "project",
            "operation": {
                "kind": "class_attribute_to_file",
                "language": "python",
                "attribute": "template",
                "target": {"kind": "project_path_suffix", "prefix": "templates/", "language": "html"},
                "relation": "renders_template"
            }
        });
        let arbitrary_attribute: SemanticRule = serde_json::from_value(wrong_attribute).unwrap();
        SemanticRule::validate(&arbitrary_attribute).unwrap();
    }
}

pub(crate) use crate::semantic::types::{
    framework_facts::{
        AttachmentRelation, ComponentConfigurationFact, EndpointRequestFact, ExtractionRuleOrigin,
        SymbolAttachmentFact, SymbolOperand,
    },
    primitives::{SourcePosition, StaticString},
};
/// Active semantic rule compiled for extraction.
#[derive(Clone, Debug)]
pub struct EffectiveSemanticRule {
    /// Framework pack name.
    pub pack: String,
    /// Semantic rule definition.
    pub rule: SemanticRule,
    /// Rule scope.
    pub scope: String,
    /// Whether the rule is actively enabled.
    pub active: bool,
}

impl EffectiveSemanticRule {
    pub(crate) fn fact(
        &self,
        occurrence: crate::semantic::SemanticOccurrence,
        path: String,
        expression: String,
        target: &SemanticTarget,
        role: crate::semantic::SemanticFactRole,
    ) -> crate::semantic::SemanticFact {
        crate::semantic::SemanticFact {
            pack: self.pack.clone(),
            rule: self.rule.id.clone(),
            identity: crate::semantic::SemanticIdentity {
                scope: self.scope.clone(),
                namespace: self.rule.namespace.clone(),
                target: target.clone(),
                path,
            },
            occurrence,
            expression,
            role,
        }
    }
}

use crate::languages::types::SyntaxContext;

pub(crate) struct SemanticRuleInput<'rules, 'a, 'tree> {
    pub(crate) effective: &'rules EffectiveSemanticRule,
    pub(crate) ctx: &'a SyntaxContext<'a, 'tree>,
    pub(crate) language: &'a str,
    pub(crate) is_call: bool,
    pub(crate) decorated_calls: &'a [tree_sitter::Node<'tree>],
}

type NodeSlotResolver<'a, 'tree> =
    &'a dyn Fn(tree_sitter::Node<'tree>, &Slot) -> Result<Option<tree_sitter::Node<'tree>>, ()>;
type NodeKeywordResolver<'a, 'tree> =
    &'a dyn Fn(tree_sitter::Node<'tree>, &str) -> Result<Option<tree_sitter::Node<'tree>>, ()>;

pub(crate) struct SemanticRuleResolvers<'a, 'rules, 'tree> {
    pub(crate) api: &'a dyn Fn(tree_sitter::Node<'tree>, &'rules Api) -> bool,
    pub(crate) slot: NodeSlotResolver<'a, 'tree>,
    pub(crate) keyword: NodeKeywordResolver<'a, 'tree>,
    pub(crate) literal: &'a dyn Fn(Option<tree_sitter::Node<'tree>>) -> StaticString,
    pub(crate) operand: &'a dyn Fn(Option<tree_sitter::Node<'tree>>) -> SymbolOperand,
    pub(crate) decorated_source: &'a dyn Fn() -> SymbolOperand,
    pub(crate) attached: &'a dyn Fn(tree_sitter::Node<'tree>, &'rules EndpointAttachment) -> bool,
}

fn resolve_endpoint_method(
    method: Result<Option<StaticString>, ()>,
    default_method: &str,
) -> StaticString {
    match method {
        Ok(None) => StaticString::Literal {
            value: default_method.to_owned(),
        },
        Ok(Some(StaticString::Literal { value })) => {
            let value = value.to_ascii_uppercase();
            if super::projections::method(&value) {
                StaticString::Literal { value }
            } else {
                StaticString::Unknown
            }
        }
        _ => StaticString::Unknown,
    }
}

fn execute_symbol_attachment_rule<'rules, 'tree>(
    input: &SemanticRuleInput<'rules, '_, 'tree>,
    resolvers: &SemanticRuleResolvers<'_, 'rules, 'tree>,
    callee: &'rules Api,
    source: &'rules AttachmentSource,
    target_slot: &'rules Slot,
    relation: AttachmentRelation,
    attachments: &mut Vec<SymbolAttachmentFact>,
) {
    let calls = match source {
        AttachmentSource::DecoratedCallable if !input.is_call => input.decorated_calls,
        AttachmentSource::Argument { .. } if input.is_call => std::slice::from_ref(&input.ctx.node),
        _ => return,
    };
    for &call in calls {
        if !(resolvers.api)(call, callee) {
            continue;
        }
        let target = match (resolvers.slot)(call, target_slot) {
            Ok(None) => continue,
            Ok(Some(node)) => (resolvers.operand)(Some(node)),
            Err(()) => SymbolOperand::Unknown,
        };
        let resolved_source = match source {
            AttachmentSource::DecoratedCallable => (resolvers.decorated_source)(),
            AttachmentSource::Argument { index } => (resolvers.operand)(
                (resolvers.slot)(call, &Slot::Argument { index: *index })
                    .ok()
                    .flatten(),
            ),
        };
        attachments.push(SymbolAttachmentFact {
            origin: ExtractionRuleOrigin::new(&input.effective.pack, &input.effective.rule.id),
            position: SourcePosition {
                line: call.start_position().row + input.ctx.offset + 1,
                column: call.start_position().column,
            },
            source: resolved_source,
            target,
            relation,
        });
    }
}

pub(crate) fn execute_semantic_rule<'rules, 'tree>(
    input: SemanticRuleInput<'rules, '_, 'tree>,
    resolvers: &SemanticRuleResolvers<'_, 'rules, 'tree>,
    attachments: &mut Vec<SymbolAttachmentFact>,
    endpoints: &mut Vec<EndpointRequestFact>,
) {
    let effective = input.effective;
    let ctx = input.ctx;
    match &effective.rule.operation {
        SemanticOperation::SymbolAttachment {
            language: selected,
            callee,
            source,
            target,
            relation,
        } if selected == input.language => {
            let relation = match relation {
                SemanticRelation::UsesModel => AttachmentRelation::UsesModel,
                SemanticRelation::References => AttachmentRelation::References,
                _ => return,
            };
            execute_symbol_attachment_rule(
                &input,
                resolvers,
                callee,
                source,
                target,
                relation,
                attachments,
            );
        }
        SemanticOperation::EndpointProjection {
            language: selected,
            callee,
            attachment,
            url_keyword,
            method_keyword,
            default_method,
        } if selected == input.language && input.is_call => {
            if !(resolvers.api)(ctx.node, callee) || !(resolvers.attached)(ctx.node, attachment) {
                return;
            }
            let url =
                (resolvers.literal)((resolvers.keyword)(ctx.node, url_keyword).ok().flatten());
            let method = (resolvers.keyword)(ctx.node, method_keyword)
                .map(|node| node.map(|node| (resolvers.literal)(Some(node))));
            let url = match url {
                StaticString::Literal { value }
                    if value.starts_with('/') && !value.starts_with("//") =>
                {
                    StaticString::Literal { value }
                }
                _ => StaticString::Unknown,
            };
            endpoints.push(EndpointRequestFact {
                origin: ExtractionRuleOrigin::new(&effective.pack, &effective.rule.id),
                position: SourcePosition {
                    line: ctx.node.start_position().row + ctx.offset + 1,
                    column: ctx.node.start_position().column,
                },
                url,
                method: resolve_endpoint_method(method, default_method),
            });
        }
        _ => {}
    }
}

pub(crate) struct ClassAttributeRequest<'a> {
    pub(crate) effective: &'a EffectiveSemanticRule,
    pub(crate) language: &'a str,
    pub(crate) attribute: &'a str,
    pub(crate) owner: &'a str,
    pub(crate) position: SourcePosition,
    pub(crate) expression: &'a str,
}

pub(crate) struct ClassAttributeResolvers<'a> {
    pub(crate) literal: &'a dyn Fn() -> Option<String>,
    pub(crate) symbol: &'a dyn Fn() -> Option<String>,
}

pub(crate) fn execute_class_attribute_rule(
    req: ClassAttributeRequest<'_>,
    resolvers: &ClassAttributeResolvers<'_>,
    facts: &mut crate::models::Facts,
) {
    use crate::semantic::SemanticFactRole;
    if let SemanticOperation::ClassAttributeToTable {
        language: selected,
        attribute: expected,
        container,
        ..
    } = &req.effective.rule.operation
    {
        if selected != req.language || expected != req.attribute {
            return;
        }
        let Some(value) = (resolvers.literal)().filter(|value| !value.is_empty()) else {
            return;
        };
        let target_owner = if let Some(container) = container {
            if !facts.nodes.iter().any(|node| {
                node.id == req.owner
                    && node.kind == crate::models::tags::NodeKind::Class
                    && node.name == *container
            }) {
                return;
            }
            let Some(parent) = facts
                .edges
                .iter()
                .find(|edge| edge.kind == "contains" && edge.dst == req.owner)
                .map(|edge| edge.src.clone())
            else {
                return;
            };
            parent
        } else {
            req.owner.to_owned()
        };
        facts.push_reference(crate::models::Reference {
            source: target_owner,
            expression: value,
            kind: "defines_table".into(),
            line: req.position.line,
            column: req.position.column,
            alias: None,
            module: None,
            dynamic: false,
            receiver_hint: None,
        });
        return;
    }
    let (identity, role, target) = match &req.effective.rule.operation {
        SemanticOperation::ClassAttributeToFile {
            language: selected,
            attribute: expected,
            target,
            relation,
        } if selected == req.language && expected == req.attribute => (
            (resolvers.literal)()
                .filter(|value| normal_relative_path(value))
                .unwrap_or_default(),
            SemanticFactRole::ClassAttributeToFile {
                attribute: req.attribute.to_owned(),
                relation: *relation,
            },
            target,
        ),
        SemanticOperation::ClassAttributeToSymbol {
            language: selected,
            attribute: expected,
            target,
            relation,
        } if selected == req.language && expected == req.attribute => (
            (resolvers.symbol)().unwrap_or_default(),
            SemanticFactRole::ClassAttributeToSymbol {
                attribute: req.attribute.to_owned(),
                relation: *relation,
            },
            target,
        ),
        _ => return,
    };
    facts.push_semantic_fact(req.effective.fact(
        crate::semantic::SemanticOccurrence {
            owner_id: req.owner.to_owned(),
            line: req.position.line,
            column: req.position.column,
        },
        identity,
        req.expression.to_owned(),
        target,
        role,
    ));
}

pub(crate) fn semantic_rule_apis(rule: &SemanticRule) -> [Option<&Api>; 2] {
    match &rule.operation {
        SemanticOperation::SymbolAttachment { callee, .. } => [Some(callee), None],
        SemanticOperation::EndpointProjection {
            callee, attachment, ..
        } => [Some(callee), Some(&attachment.callee)],
        _ => [None, None],
    }
}

pub(crate) fn imported_rule_candidates(
    rules: &[super::syntax::SyntaxRule],
    indices: &[usize],
    imports: &std::collections::HashMap<(&str, &str), Vec<(&str, usize)>>,
) -> std::collections::HashMap<String, Vec<usize>> {
    use super::syntax::SyntaxOperation;
    let mut candidates = std::collections::HashMap::<String, Vec<usize>>::new();
    for (index, rule) in indexed_rules(rules, indices.iter().copied()) {
        let (module, export) = match &rule.operation {
            SyntaxOperation::RenderContext { module, export, .. }
            | SyntaxOperation::NamedRouteCall { module, export, .. } => (module, export),
            SyntaxOperation::TemplateLoader {
                module,
                environment,
                ..
            } => (module, environment),
            _ => continue,
        };
        for &(alias, _) in imports
            .get(&(module.as_str(), export.as_str()))
            .into_iter()
            .flatten()
        {
            candidates.entry(alias.to_owned()).or_default().push(index);
        }
    }
    candidates
}

pub(crate) fn indexed_rules<T, I>(rules: &[T], indices: I) -> impl Iterator<Item = (usize, &T)>
where
    I: IntoIterator<Item = usize>,
{
    indices.into_iter().map(move |index| (index, &rules[index]))
}

pub(crate) fn scoped_relative_path(scope: &str, relative: &str) -> String {
    if scope.is_empty() {
        relative.to_owned()
    } else {
        format!("{scope}/{relative}")
    }
}

pub(crate) fn relative_under_directory<'a>(
    path: &'a str,
    project: &str,
    root: &str,
) -> Option<&'a str> {
    if project.is_empty() {
        path.strip_prefix(root)?.strip_prefix('/')
    } else {
        path.strip_prefix(project)?
            .strip_prefix('/')?
            .strip_prefix(root)?
            .strip_prefix('/')
    }
}

pub(crate) fn matching_component_configurations<'a>(
    configurations: impl IntoIterator<Item = &'a ComponentConfigurationFact>,
    rule: &'a super::syntax::SyntaxRule,
) -> impl Iterator<Item = &'a ComponentConfigurationFact> {
    configurations
        .into_iter()
        .filter(move |fact| fact.origin.pack == rule.pack && fact.origin.rule == rule.id)
}
