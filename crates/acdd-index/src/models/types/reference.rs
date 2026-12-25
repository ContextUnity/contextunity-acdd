//! Unlinked source references and the syntax evidence that guides their resolution.
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
/// Syntax evidence that helps resolve a reference or its receiver.
pub enum ReceiverHint {
    /// A typed component field admitted by a source-proven macro rule.
    ConfiguredTypedMember {
        /// Actual effective operation identity.
        origin: crate::semantic::types::framework_facts::ExtractionRuleOrigin,
        /// Exact indexed field identity.
        field_id: crate::models::SymbolNodeId,
    },
    /// A callable result admitted by an existing component macro role.
    ConfiguredMacroCallable {
        /// Actual effective operation identity.
        origin: crate::semantic::types::framework_facts::ExtractionRuleOrigin,
        /// Lexical producer whose shadowing invalidates this evidence.
        producer: String,
    },
    /// A reference whose interpretation was admitted by a finite extraction rule.
    ConfiguredReference {
        /// Actual effective pack and operation identity.
        origin: crate::semantic::types::framework_facts::ExtractionRuleOrigin,
    },
    /// A named route key admitted by an effective extraction rule.
    NamedRoute {
        /// Authoritative originating manifest and rule.
        origin: crate::semantic::types::framework_facts::ExtractionRuleOrigin,
        /// Literal route key, independent of display expression spelling.
        key: String,
    },
    /// Member access on a string literal receiver.
    StringLiteral {
        /// Accessed member name.
        member: String,
    },
    /// Member access on the result of a call.
    CallResult {
        /// Called expression that supplies the receiver.
        callee: String,
        /// Accessed member name.
        member: String,
    },
    /// Member access on a bounded, canonical typed receiver expression.
    TypedCallResult {
        /// Canonical receiver expression and its original source evidence.
        #[serde(
            deserialize_with = "crate::semantic::types::validation::deserialize_typed_receiver"
        )]
        value: crate::semantic::types::model::ValueExpr,
        /// Accessed member.
        member: String,
    },
    /// Member access on an object constructed by a call.
    ConstructorResult {
        /// Constructor expression that supplies the receiver.
        callee: String,
        /// Accessed member name.
        member: String,
    },
    /// Member access through the superclass receiver.
    Super {
        /// Accessed member name.
        member: String,
    },
    /// Vue template identifier declared by the same file's script setup.
    VueSetupBinding,
    /// Custom Vue template element, distinct from a JavaScript expression.
    VueComponentTag,
    /// Vue template member proven by a same-file typed `defineProps` declaration.
    VueTypedPropMember {
        /// Stable ID of the indexed type-literal property.
        field_id: crate::models::SymbolNodeId,
    },
    /// Call through a proven same-file `defineEmits` setup binding.
    VueSetupMacroCallable,
    /// Legacy runtime-callable hint; current runtime admission requires an effective rule.
    VueSetupRuntimeCallable,
    /// TypeScript import binding available only in a type position.
    TypeOnlyImport,
    /// Exact synchronous classic script source declared by an HTML script tag.
    HtmlClassicScriptSource,
    /// Identifier or path appearing in a value position (container, assignment, branch, return, or call argument).
    ValuePosition,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
/// Unlinked source reference awaiting cross-file resolution.
pub struct Reference {
    /// Stable identifier of the containing declaration.
    pub source: String,
    /// Referenced source expression.
    pub expression: String,
    /// Reference category used by the linker.
    pub kind: String,
    /// One-based source line.
    pub line: usize,
    #[serde(default)]
    /// Byte column within the source line.
    pub column: usize,
    /// Import alias when the source binds another name.
    pub alias: Option<String>,
    /// Imported module path when known.
    pub module: Option<String>,
    #[serde(default)]
    /// Whether resolution depends on runtime behavior.
    pub dynamic: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    /// Syntax-derived receiver evidence, if available.
    pub receiver_hint: Option<ReceiverHint>,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    /// Whether this reference lies inside the body of a profile-declared loop construct.
    pub in_loop: bool,
}

impl Reference {
    /// Builds a plain (non-import, non-dynamic) reference fact.
    pub(crate) fn plain(
        source: impl Into<String>,
        expression: impl Into<String>,
        kind: &str,
        line: usize,
        column: usize,
        receiver_hint: Option<ReceiverHint>,
    ) -> Self {
        Self {
            source: source.into(),
            expression: expression.into(),
            kind: kind.into(),
            line,
            column,
            alias: None,
            module: None,
            dynamic: false,
            receiver_hint,
            in_loop: false,
        }
    }

    pub fn position(&self) -> crate::semantic::types::primitives::SourcePosition {
        crate::semantic::types::primitives::SourcePosition {
            line: self.line,
            column: self.column,
        }
    }

    pub fn set_column(&mut self, column: usize) {
        self.column = column;
    }

    /// Marks the reference as resolvable without runtime behavior.
    pub fn mark_static(&mut self) {
        self.dynamic = false;
    }

    /// Records `hint` as the syntax-derived receiver evidence.
    pub fn set_receiver_hint(&mut self, hint: impl Into<Option<ReceiverHint>>) {
        self.receiver_hint = hint.into();
    }
}
