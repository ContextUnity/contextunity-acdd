//! Input schema of the `lint.lint` gate check.

use crate::lint_contract::closed_enums::{LintCategory, LintSeverity};
use acdd_core::contracts::schema::{AdditionalPropertiesDef, SchemaDef};
use serde_json::Value;

/// Canonical `SchemaDef` for the `lint.lint` gate check input parameters.
pub fn lint_check_input_schema() -> SchemaDef {
    let mut category_item = SchemaDef::string();
    category_item.enum_values = Some(
        LintCategory::ALL
            .iter()
            .map(|c| Value::String(c.as_str().to_owned()))
            .collect(),
    );
    let mut severity_schema = SchemaDef::string();
    severity_schema.enum_values = Some(
        LintSeverity::ALL
            .iter()
            .map(|s| Value::String(s.as_str().to_owned()))
            .collect(),
    );
    let mut non_empty_str = SchemaDef::string();
    non_empty_str.min_length = Some(1);

    let mut root = SchemaDef::object();
    root.properties
        .insert("categories".to_owned(), SchemaDef::array(category_item));
    root.properties
        .insert("severity".to_owned(), severity_schema);
    root.properties
        .insert("rules".to_owned(), SchemaDef::array(non_empty_str.clone()));
    root.properties.insert("target".to_owned(), non_empty_str);
    root.additional_properties = Some(AdditionalPropertiesDef::Boolean(false));
    root
}
