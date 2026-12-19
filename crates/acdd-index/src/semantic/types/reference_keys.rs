//! Semantic reference keys a scope's value-flow facts expose to linker hydration.

use super::framework_facts::{NamedBindingRole, SymbolOperand};
use super::model::{ValueExpr, ValueFlowFacts};
use super::primitives::{StaticString, TypeExpr};
use crate::models::details::NodeDetailKey;
use crate::semantic::builtins::python_literal_type;

fn visit_symbol_operand<'a>(value: &'a SymbolOperand, visit: &mut impl FnMut(&'a str)) {
    match value {
        SymbolOperand::Node { id } => visit(id),
        SymbolOperand::Name { expression } => visit(expression),
        SymbolOperand::Unknown => {}
    }
}

fn visit_static_string_key<'a>(value: &'a StaticString, visit: &mut impl FnMut(&'a str)) {
    if let StaticString::Literal { value } = value {
        visit(value);
    }
}

impl ValueFlowFacts {
    /// Performs reference keys.
    pub fn reference_keys<'a>(&'a self, mut visit: impl FnMut(&'a str)) {
        fn type_keys<'a>(ty: &'a TypeExpr, visit: &mut impl FnMut(&'a str), depth: usize) {
            if depth >= 8 {
                return;
            }
            match ty {
                TypeExpr::Named { name } => visit(name),
                TypeExpr::Applied { base, args } => {
                    if !matches!(base.as_str(), "&" | "&mut") {
                        visit(base);
                    }
                    for argument in args.iter().take(16) {
                        type_keys(argument, visit, depth + 1);
                    }
                }
                TypeExpr::RustRange { item } | TypeExpr::RustArray { item } => {
                    type_keys(item, visit, depth + 1)
                }
                TypeExpr::RustCallArguments { args } => {
                    for argument in args.iter().take(16) {
                        type_keys(argument, visit, depth + 1);
                    }
                }
                TypeExpr::Unknown | TypeExpr::Path { .. } => {}
            }
        }
        fn value_keys<'a>(value: &'a ValueExpr, visit: &mut impl FnMut(&'a str), depth: usize) {
            if depth >= 8 {
                return;
            }
            match value {
                ValueExpr::Annotated { type_expr } => type_keys(type_expr, visit, 0),
                ValueExpr::Construct { callee } => {
                    if python_literal_type(callee).is_none() {
                        visit(callee);
                    }
                }
                ValueExpr::Call { callee, site } => {
                    visit(callee);
                    if let Some(receiver) = site.as_ref().and_then(|site| site.receiver.as_deref())
                    {
                        value_keys(receiver, visit, depth + 1);
                    }
                }
                ValueExpr::Await { value } => value_keys(value, visit, depth + 1),
                ValueExpr::LoopElement { iterable, .. } => visit(iterable),
                ValueExpr::Scoped { value, .. } => value_keys(value, visit, depth + 1),
                ValueExpr::BranchJoin { alternatives } => {
                    for alternative in alternatives {
                        value_keys(alternative, visit, depth + 1);
                    }
                }
                ValueExpr::Alias { name } => visit(name),
                ValueExpr::Field { receiver, member } => {
                    visit(receiver);
                    visit(member);
                }
                ValueExpr::Project { value, member } | ValueExpr::RustField { value, member } => {
                    value_keys(value, visit, depth + 1);
                    visit(member);
                }
                ValueExpr::RustProject { value, .. } => value_keys(value, visit, depth + 1),
                ValueExpr::CallbackParam { callee, .. } => {
                    value_keys(callee, visit, depth + 1);
                }
                ValueExpr::Object { .. } | ValueExpr::RustClosure | ValueExpr::Unknown => {}
            }
        }
        for ty in self
            .return_type
            .iter()
            .chain(self.async_return_type.iter())
            .chain(self.alias_type.iter())
            .chain(self.callable_signature.iter().flat_map(|sig| {
                sig.return_type
                    .iter()
                    .chain(sig.params.iter().flat_map(|param| {
                        std::iter::once(&param.type_expr).chain(param.callback_params.iter())
                    }))
            }))
        {
            type_keys(ty, &mut visit, 0);
        }
        for fact in self.collection_elements() {
            type_keys(&fact.element_type, &mut visit, 0);
        }
        for fact in self.vue_slots() {
            type_keys(&fact.type_expr, &mut visit, 0);
        }
        for value in self
            .return_value
            .iter()
            .chain(self.bindings.iter().map(|fact| &fact.value))
            .chain(self.branch_joins.iter().map(|fact| &fact.value))
            .chain(self.fields.iter().map(|fact| &fact.value))
        {
            value_keys(value, &mut visit, 0);
        }
        for fact in self.symbol_attachments() {
            visit_symbol_operand(&fact.source, &mut visit);
            visit_symbol_operand(&fact.target, &mut visit);
        }
        for fact in self.named_bindings() {
            match &fact.role {
                NamedBindingRole::Definition { target, .. } => {
                    visit_symbol_operand(target, &mut visit);
                }
                NamedBindingRole::RegistryDefinition { receiver, target } => {
                    visit_symbol_operand(receiver, &mut visit);
                    visit_symbol_operand(target, &mut visit);
                }
                NamedBindingRole::Reference => {}
            }
            visit(&fact.domain);
            visit_static_string_key(&fact.key, &mut visit);
        }
        for fact in self.factory_results() {
            visit(&fact.binding);
            for member in &fact.members {
                visit(&member.name);
                visit(member.declaration_name());
            }
        }
        for fact in self.endpoint_requests() {
            visit_static_string_key(&fact.url, &mut visit);
            visit_static_string_key(&fact.method, &mut visit);
        }
    }

    /// Performs reference keys from details.
    pub fn reference_keys_from_details<'a>(
        details: &'a serde_json::Value,
        visit: impl FnMut(&'a str),
    ) {
        if let Some(flow) = details.get("value_flow") {
            Self::reference_keys_from_value(flow, visit);
        }
    }

    fn walk_type_reference_keys<'a>(
        value: &'a serde_json::Value,
        visit: &mut impl FnMut(&'a str),
        depth: usize,
    ) {
        if depth >= 8 {
            return;
        }
        match value.get("kind").and_then(serde_json::Value::as_str) {
            Some("named") => {
                if let Some(name) = value.get("name").and_then(serde_json::Value::as_str) {
                    visit(name);
                }
            }
            Some("applied") => {
                if let Some(base) = value.get("base").and_then(serde_json::Value::as_str) {
                    visit(base);
                }
                if let Some(args) = value.get("args").and_then(serde_json::Value::as_array) {
                    for argument in args.iter().take(16) {
                        Self::walk_type_reference_keys(argument, visit, depth + 1);
                    }
                }
            }
            _ => {}
        }
    }

    fn walk_value_reference_keys<'a>(
        value: &'a serde_json::Value,
        visit: &mut impl FnMut(&'a str),
        depth: usize,
    ) {
        if depth >= 8 {
            return;
        }
        match value.get("kind").and_then(serde_json::Value::as_str) {
            Some("scoped" | "await") => {
                if let Some(inner) = value.get("value") {
                    Self::walk_value_reference_keys(inner, visit, depth + 1);
                }
                return;
            }
            Some("callback_param") => {
                if let Some(callee) = value.get("callee") {
                    Self::walk_value_reference_keys(callee, visit, depth + 1);
                }
                return;
            }
            Some("branch_join") => {
                if let Some(alternatives) = value
                    .get("alternatives")
                    .and_then(serde_json::Value::as_array)
                {
                    for alternative in alternatives {
                        Self::walk_value_reference_keys(alternative, visit, depth + 1);
                    }
                }
                return;
            }
            _ => {}
        }
        let fields: &[&str] = match value.get("kind").and_then(serde_json::Value::as_str) {
            Some("annotated") => {
                if let Some(ty) = value.get("type_expr") {
                    Self::walk_type_reference_keys(ty, visit, 0);
                }
                &[]
            }
            Some("construct")
                if value
                    .get("callee")
                    .and_then(serde_json::Value::as_str)
                    .is_some_and(|callee| python_literal_type(callee).is_some()) =>
            {
                &[]
            }
            Some("construct" | "call") => &["callee"],
            Some("alias") => &["name"],
            Some("loop_element") => &["iterable"],
            Some("field") => &["receiver", "member"],
            _ => &[],
        };
        for field in fields {
            if let Some(name) = value.get(field).and_then(serde_json::Value::as_str) {
                visit(name);
            }
        }
    }

    fn visit_flow_fact_entry<'a>(fact: &'a serde_json::Value, visit: &mut impl FnMut(&'a str)) {
        for operand in [
            fact.get("source"),
            fact.get("target"),
            fact.get("role").and_then(|role| role.get("target")),
            fact.get("role").and_then(|role| role.get("receiver")),
        ]
        .into_iter()
        .flatten()
        {
            for field in ["id", "expression"] {
                if let Some(value) = operand.get(field).and_then(serde_json::Value::as_str) {
                    visit(value);
                }
            }
        }
        for field in ["binding", "domain"] {
            if let Some(value) = fact.get(field).and_then(serde_json::Value::as_str) {
                visit(value);
            }
        }
        for member in fact
            .get("members")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
        {
            if let Some(name) = member.get("name").and_then(serde_json::Value::as_str) {
                visit(name);
            }
            if let Some(name) = member
                .get("target")
                .and_then(|target| target.get("name"))
                .and_then(serde_json::Value::as_str)
            {
                visit(name);
            }
        }
        for field in ["key", "url", "method"] {
            if let Some(value) = fact
                .get(field)
                .filter(|value| value["kind"] == "literal")
                .and_then(|value| value.get("value"))
                .and_then(serde_json::Value::as_str)
            {
                visit(value);
            }
        }
    }

    pub fn reference_keys_from_value<'a>(
        flow: &'a serde_json::Value,
        mut visit: impl FnMut(&'a str),
    ) {
        for key in [
            NodeDetailKey::RETURN_TYPE,
            "async_return_type",
            "alias_type",
        ] {
            if let Some(ty) = flow.get(key) {
                Self::walk_type_reference_keys(ty, &mut visit, 0);
            }
        }
        if let Some(sig) = flow.get("callable_signature") {
            Self::visit_callable_signature_keys(sig, &mut visit);
        }
        for (array_key, field_key) in [
            ("collection_elements", "element_type"),
            ("vue_slots", "type_expr"),
        ] {
            for fact in flow
                .get(array_key)
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(ty) = fact.get(field_key) {
                    Self::walk_type_reference_keys(ty, &mut visit, 0);
                }
            }
        }
        if let Some(value) = flow.get("return_value") {
            Self::walk_value_reference_keys(value, &mut visit, 0);
        }
        for key in ["bindings", "branch_joins", "fields"] {
            for fact in flow
                .get(key)
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
            {
                if let Some(value) = fact.get("value") {
                    Self::walk_value_reference_keys(value, &mut visit, 0);
                }
            }
        }
        for key in [
            "symbol_attachments",
            "named_bindings",
            "factory_results",
            "endpoint_requests",
        ] {
            for fact in flow
                .get(key)
                .and_then(serde_json::Value::as_array)
                .into_iter()
                .flatten()
            {
                Self::visit_flow_fact_entry(fact, &mut visit);
            }
        }
    }

    fn visit_callable_signature_keys<'a>(
        sig: &'a serde_json::Value,
        visit: &mut impl FnMut(&'a str),
    ) {
        if let Some(ty) = sig.get("return_type") {
            Self::walk_type_reference_keys(ty, visit, 0);
        }
        for param in sig
            .get("params")
            .and_then(serde_json::Value::as_array)
            .into_iter()
            .flatten()
        {
            for ty in param.get("type_expr").into_iter().chain(
                param
                    .get("callback_params")
                    .and_then(serde_json::Value::as_array)
                    .into_iter()
                    .flatten(),
            ) {
                Self::walk_type_reference_keys(ty, visit, 0);
            }
        }
    }
}
