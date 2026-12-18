//! External `.acdd/specs/*.yaml` schema file shape and its merge into a referencing `SpecConfig`.

use super::constants::DEFAULT_SPEC_DIGITS;
use super::schema::{deserialize_optional_spec_fields, SpecConfig, SpecItemConfig};
use crate::contracts::schema::SchemaDef;
use crate::errors::AcddError;
use serde::Deserialize;
use std::collections::BTreeMap;

/// Parsed external `.acdd/specs/*.yaml` schema file merged into a referencing `SpecConfig`.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct ExternalSpecFile {
    #[serde(default)]
    pub(super) base: Option<String>,
    #[serde(default, rename = "ref")]
    pub(super) spec_ref: Option<String>,
    #[serde(default)]
    pub(super) workflow: Option<String>,
    #[serde(default)]
    pub(super) roadmap: Option<bool>,
    #[serde(default)]
    pub(super) prefixes: Option<Vec<String>>,
    #[serde(default)]
    pub(super) digits: Option<usize>,
    #[serde(default, deserialize_with = "deserialize_optional_spec_fields")]
    pub(super) fields: Option<SchemaDef>,
    #[serde(default)]
    pub(super) items: BTreeMap<String, SpecItemConfig>,
}

fn merge_fields_schema(
    base: Option<SchemaDef>,
    overlay: Option<SchemaDef>,
    ctx: &str,
) -> std::result::Result<Option<SchemaDef>, AcddError> {
    match (base, overlay) {
        (None, None) => Ok(None),
        (Some(s), None) | (None, Some(s)) => Ok(Some(s)),
        (Some(mut base_s), Some(overlay_s)) => {
            base_s.merge_object_overlay(&overlay_s, ctx)?;
            Ok(Some(base_s))
        }
    }
}

impl SpecConfig {
    /// Merges an external spec file under local declarations: local `workflow`/`roadmap`/item tokens win,
    /// `prefixes`/`digits` fill only when not explicitly declared, and field schemas overlay the external base.
    pub(super) fn absorb_external(
        &mut self,
        name: &str,
        ext: ExternalSpecFile,
        explicit_prefixes: bool,
        explicit_digits: bool,
    ) -> std::result::Result<(), AcddError> {
        self.workflow = self.workflow.take().or(ext.workflow);
        self.roadmap = self.roadmap.or(ext.roadmap);
        if !explicit_prefixes && self.prefixes.is_empty() {
            if let Some(prefixes) = ext.prefixes {
                self.prefixes = prefixes;
            }
        }
        if !explicit_digits && self.digits == DEFAULT_SPEC_DIGITS {
            if let Some(digits) = ext.digits {
                self.digits = digits;
            }
        }
        self.fields = merge_fields_schema(
            ext.fields,
            self.fields.take(),
            &format!("specs.{name}.fields"),
        )?;
        for (col_key, ext_item) in ext.items {
            if let Some(local_item) = self.items.get_mut(&col_key) {
                local_item.item = local_item.item.take().or(ext_item.item);
                local_item.fields = merge_fields_schema(
                    ext_item.fields,
                    local_item.fields.take(),
                    &format!("specs.{name}.items.{col_key}.fields"),
                )?;
            } else {
                self.items.insert(col_key, ext_item);
            }
        }
        Ok(())
    }
}
