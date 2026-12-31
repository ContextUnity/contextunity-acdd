//! Typed binary encoding for extracted facts and their semantic sidecars.

use super::bundle::TypedFacts;
use super::flow_store::{FlowState, FlowStore};
use super::semantic_store::{SemanticEntry, SemanticState};
use crate::models::facts::Facts;
use crate::models::semantic::NodeSemanticEntry;
use crate::models::types::{Diagnostic, DocSection, Edge, Node, ReceiverHint, Reference};

pub trait BinaryEncode {
    fn encode(&self, buf: &mut Vec<u8>);
}
pub(crate) trait BinaryDecode: Sized {
    fn decode(bytes: &[u8], cursor: &mut usize) -> Option<Self>;
}

macro_rules! number_codec {
    ($($ty:ty),+ $(,)?) => {$ (
        impl BinaryEncode for $ty { fn encode(&self, buf: &mut Vec<u8>) { buf.extend_from_slice(&self.to_le_bytes()); } }
        impl BinaryDecode for $ty {
            fn decode(bytes: &[u8], cursor: &mut usize) -> Option<Self> {
                let end = cursor.checked_add(std::mem::size_of::<Self>())?;
                let value = Self::from_le_bytes(bytes.get(*cursor..end)?.try_into().ok()?);
                *cursor = end; Some(value)
            }
        }
    )+};
}
number_codec!(u8, u32, u64, i64, f64);

impl BinaryEncode for usize {
    fn encode(&self, buf: &mut Vec<u8>) {
        (*self as u64).encode(buf);
    }
}
impl BinaryDecode for usize {
    fn decode(bytes: &[u8], cursor: &mut usize) -> Option<Self> {
        Self::try_from(u64::decode(bytes, cursor)?).ok()
    }
}
impl BinaryEncode for bool {
    fn encode(&self, buf: &mut Vec<u8>) {
        u8::from(*self).encode(buf);
    }
}
impl BinaryDecode for bool {
    fn decode(bytes: &[u8], cursor: &mut usize) -> Option<Self> {
        match u8::decode(bytes, cursor)? {
            0 => Some(false),
            1 => Some(true),
            _ => None,
        }
    }
}
impl BinaryEncode for str {
    fn encode(&self, buf: &mut Vec<u8>) {
        encode_len(self.len(), buf);
        buf.extend_from_slice(self.as_bytes());
    }
}
impl BinaryEncode for String {
    fn encode(&self, buf: &mut Vec<u8>) {
        self.as_str().encode(buf);
    }
}
impl BinaryDecode for String {
    fn decode(bytes: &[u8], cursor: &mut usize) -> Option<Self> {
        let len = usize::try_from(u32::decode(bytes, cursor)?).ok()?;
        let end = cursor.checked_add(len)?;
        let value = std::str::from_utf8(bytes.get(*cursor..end)?)
            .ok()?
            .to_owned();
        *cursor = end;
        Some(value)
    }
}
macro_rules! wire_tag_codec {
    ($($tag:ty),+ $(,)?) => {$(
        impl BinaryEncode for $tag {
            fn encode(&self, buf: &mut Vec<u8>) {
                self.as_str().encode(buf);
            }
        }
        impl BinaryDecode for $tag {
            fn decode(bytes: &[u8], cursor: &mut usize) -> Option<Self> {
                Self::parse(&String::decode(bytes, cursor)?)
            }
        }
    )+};
}
wire_tag_codec!(
    crate::models::tags::NodeKind,
    crate::models::tags::LanguageId
);
impl<T: BinaryEncode> BinaryEncode for Option<T> {
    fn encode(&self, buf: &mut Vec<u8>) {
        self.is_some().encode(buf);
        if let Some(value) = self {
            value.encode(buf);
        }
    }
}
impl<T: BinaryDecode> BinaryDecode for Option<T> {
    fn decode(bytes: &[u8], cursor: &mut usize) -> Option<Self> {
        match u8::decode(bytes, cursor)? {
            0 => Some(None),
            1 => Some(Some(T::decode(bytes, cursor)?)),
            _ => None,
        }
    }
}
impl BinaryEncode for crate::models::SymbolNodeId {
    fn encode(&self, buf: &mut Vec<u8>) {
        self.0.encode(buf);
    }
}
impl BinaryDecode for crate::models::SymbolNodeId {
    fn decode(bytes: &[u8], cursor: &mut usize) -> Option<Self> {
        String::decode(bytes, cursor).map(Self)
    }
}
impl BinaryEncode for acdd_core::contracts::ids::DocId {
    fn encode(&self, buf: &mut Vec<u8>) {
        self.as_str().encode(buf);
    }
}
impl BinaryDecode for acdd_core::contracts::ids::DocId {
    fn decode(bytes: &[u8], cursor: &mut usize) -> Option<Self> {
        // allow-discard: invalid persisted DocId fails decoding cleanly by returning None
        String::decode(bytes, cursor).and_then(|s| Self::new(s).ok())
    }
}
impl<T: BinaryEncode> BinaryEncode for [T] {
    fn encode(&self, buf: &mut Vec<u8>) {
        encode_items(self.iter(), buf);
    }
}
impl<T: BinaryEncode> BinaryEncode for Vec<T> {
    fn encode(&self, buf: &mut Vec<u8>) {
        self.as_slice().encode(buf);
    }
}
pub(super) fn collection_count(bytes: &[u8], cursor: &mut usize) -> Option<usize> {
    let count = usize::try_from(u32::decode(bytes, cursor)?).ok()?;
    (count <= bytes.len().saturating_sub(*cursor)).then_some(count)
}
fn decode_items<C, T>(
    bytes: &[u8],
    cursor: &mut usize,
    init: impl FnOnce(usize) -> C,
    mut insert: impl FnMut(&mut C, T),
) -> Option<C>
where
    T: BinaryDecode,
{
    let count = collection_count(bytes, cursor)?;
    let mut values = init(count);
    for _ in 0..count {
        insert(&mut values, T::decode(bytes, cursor)?);
    }
    Some(values)
}
impl<T: BinaryDecode> BinaryDecode for Vec<T> {
    fn decode(bytes: &[u8], cursor: &mut usize) -> Option<Self> {
        decode_items(bytes, cursor, Vec::with_capacity, Vec::push)
    }
}
impl<T: BinaryEncode> BinaryEncode for std::collections::BTreeSet<T> {
    fn encode(&self, buf: &mut Vec<u8>) {
        encode_items(self.iter(), buf);
    }
}
impl<T: BinaryDecode + Ord> BinaryDecode for std::collections::BTreeSet<T> {
    fn decode(bytes: &[u8], cursor: &mut usize) -> Option<Self> {
        decode_items(
            bytes,
            cursor,
            |_| Self::new(),
            |set, value| {
                set.insert(value);
            },
        )
    }
}

/// Writes a collection length as the `u32` wire prefix every typed-facts sequence uses.
pub(super) fn encode_len(len: usize, buf: &mut Vec<u8>) {
    u32::try_from(len)
        .expect("typed-facts sequence length exceeds the u32 wire prefix")
        .encode(buf);
}

pub(super) fn encode_items<I>(items: I, buf: &mut Vec<u8>)
where
    I: ExactSizeIterator,
    I::Item: BinaryEncode,
{
    encode_len(items.len(), buf);
    for item in items {
        item.encode(buf);
    }
}

impl<T: BinaryEncode + ?Sized> BinaryEncode for &T {
    fn encode(&self, buf: &mut Vec<u8>) {
        (**self).encode(buf);
    }
}
impl<T: BinaryEncode> BinaryEncode for Box<T> {
    fn encode(&self, buf: &mut Vec<u8>) {
        (**self).encode(buf);
    }
}
impl<T: BinaryDecode> BinaryDecode for Box<T> {
    fn decode(bytes: &[u8], cursor: &mut usize) -> Option<Self> {
        Some(Box::new(T::decode(bytes, cursor)?))
    }
}
impl<A: BinaryEncode, B: BinaryEncode> BinaryEncode for (A, B) {
    fn encode(&self, buf: &mut Vec<u8>) {
        self.0.encode(buf);
        self.1.encode(buf);
    }
}
impl<A: BinaryDecode, B: BinaryDecode> BinaryDecode for (A, B) {
    fn decode(bytes: &[u8], cursor: &mut usize) -> Option<Self> {
        Some((A::decode(bytes, cursor)?, B::decode(bytes, cursor)?))
    }
}
impl<K: BinaryEncode, V: BinaryEncode> BinaryEncode for std::collections::BTreeMap<K, V> {
    fn encode(&self, buf: &mut Vec<u8>) {
        encode_items(self.iter(), buf);
    }
}
impl<K: BinaryDecode + Ord, V: BinaryDecode> BinaryDecode for std::collections::BTreeMap<K, V> {
    fn decode(bytes: &[u8], cursor: &mut usize) -> Option<Self> {
        decode_items(
            bytes,
            cursor,
            |_| Self::new(),
            |map, (k, v)| {
                map.insert(k, v);
            },
        )
    }
}
impl BinaryEncode for serde_json::Value {
    fn encode(&self, buf: &mut Vec<u8>) {
        match self {
            Self::Null => 0u8.encode(buf),
            Self::Bool(false) => 1u8.encode(buf),
            Self::Bool(true) => 2u8.encode(buf),
            Self::Number(number) if number.is_i64() => {
                3u8.encode(buf);
                number.as_i64().expect("signed JSON number").encode(buf);
            }
            Self::Number(number) if number.is_u64() => {
                4u8.encode(buf);
                number.as_u64().expect("unsigned JSON number").encode(buf);
            }
            Self::Number(number) => {
                5u8.encode(buf);
                number.as_f64().expect("finite JSON number").encode(buf);
            }
            Self::String(value) => {
                6u8.encode(buf);
                value.encode(buf);
            }
            Self::Array(values) => {
                7u8.encode(buf);
                values.encode(buf);
            }
            Self::Object(values) => {
                8u8.encode(buf);
                encode_len(values.len(), buf);
                for (key, value) in values {
                    key.encode(buf);
                    value.encode(buf);
                }
            }
        }
    }
}
impl BinaryDecode for serde_json::Value {
    fn decode(bytes: &[u8], cursor: &mut usize) -> Option<Self> {
        use serde_json::{Map, Number, Value};
        match u8::decode(bytes, cursor)? {
            0 => Some(Value::Null),
            1 => Some(Value::Bool(false)),
            2 => Some(Value::Bool(true)),
            3 => Some(Value::Number(Number::from(i64::decode(bytes, cursor)?))),
            4 => Some(Value::Number(Number::from(u64::decode(bytes, cursor)?))),
            5 => Some(Value::Number(Number::from_f64(f64::decode(
                bytes, cursor,
            )?)?)),
            6 => Some(Value::String(String::decode(bytes, cursor)?)),
            7 => Some(Value::Array(Vec::decode(bytes, cursor)?)),
            8 => {
                let count = collection_count(bytes, cursor)?;
                let mut values = Map::new();
                for _ in 0..count {
                    let key = String::decode(bytes, cursor)?;
                    let value = Value::decode(bytes, cursor)?;
                    if values.insert(key, value).is_some() {
                        return None;
                    }
                }
                Some(Value::Object(values))
            }
            _ => None,
        }
    }
}

#[macro_export]
macro_rules! struct_codecs {
    ($($ty:ty { $($field:ident),+ $(,)? };)+) => {
        $(
            impl $crate::semantic::typed_facts::binary::BinaryEncode for $ty {
                fn encode(&self, buf: &mut Vec<u8>) {
                    $(self.$field.encode(buf);)+
                }
            }
            impl $crate::semantic::typed_facts::binary::BinaryDecode for $ty {
                fn decode(bytes: &[u8], cursor: &mut usize) -> Option<Self> {
                    Some(Self { $($field: $crate::semantic::typed_facts::binary::BinaryDecode::decode(bytes, cursor)?,)+ })
                }
            }
        )+
    };
}

macro_rules! validated_struct_codec {
    ($ty:ty { $($field:ident),+ $(,)? } => $validate:expr) => {
        impl BinaryEncode for $ty {
            fn encode(&self, buf: &mut Vec<u8>) { $(self.$field.encode(buf);)+ }
        }
        impl BinaryDecode for $ty {
            fn decode(bytes: &[u8], cursor: &mut usize) -> Option<Self> {
                let value = Self { $($field: BinaryDecode::decode(bytes, cursor)?,)+ };
                Some(value).and_then($validate)
            }
        }
    };
}

struct_codecs! {
    NodeSemanticEntry { bindings, rebindings, param_types, admitted };
    crate::semantic::types::primitives::TypeAnnotation { text, expr };
    crate::languages::manifests::semantic::FileActivationSignals { syntax_attributes };
    Node { id, kind, name, qualname, path, line, end_line, is_test, language, generated, details, native_semantic };
    Edge { src, dst, kind, path, line, evidence, confidence, in_loop };
    Reference { source, expression, kind, line, column, alias, module, dynamic, receiver_hint, in_loop };
    DocSection { doc_id, path, section_title, doc_type, content, invariants, referenced_symbols, mtime, size, is_invariant };
    Diagnostic { path, line, message };
}
macro_rules! enum_codec {
    ($ty:ty { $($tag:literal => $variant:ident $( { $($field:ident),+ } )?),+ $(,)? } => $validate:expr) => {
        impl BinaryEncode for $ty {
            fn encode(&self, buf: &mut Vec<u8>) {
                match self { $(Self::$variant $({ $($field),+ })? => {
                    let tag: u8 = $tag;
                    tag.encode(buf);
                    $($( $field.encode(buf); )+)?
                },)+ }
            }
        }
        impl BinaryDecode for $ty {
            fn decode(bytes: &[u8], cursor: &mut usize) -> Option<Self> {
                let value = match u8::decode(bytes, cursor)? {
                    $($tag => Self::$variant $({ $($field: BinaryDecode::decode(bytes, cursor)?),+ })?,)+
                    _ => return None,
                };
                Some(value).and_then($validate)
            }
        }
    };
    ($ty:ty { $($tag:literal => $variant:ident $( { $($field:ident),+ } )?),+ $(,)? }) => {
        enum_codec!($ty { $($tag => $variant $( { $($field),+ } )?),+ } => Some);
    };
}
macro_rules! tuple_enum_codec {
    ($ty:ty { $($tag:literal => $variant:ident($payload:ty)),+ $(,)? }) => {
        impl BinaryEncode for $ty {
            fn encode(&self, buf: &mut Vec<u8>) {
                match self {
                    $(Self::$variant(value) => {
                        ($tag as u8).encode(buf);
                        value.encode(buf);
                    },)+
                }
            }
        }
        impl BinaryDecode for $ty {
            fn decode(bytes: &[u8], cursor: &mut usize) -> Option<Self> {
                match u8::decode(bytes, cursor)? {
                    $($tag => Some(Self::$variant(
                        <$payload as BinaryDecode>::decode(bytes, cursor)?,
                    )),)+
                    _ => None,
                }
            }
        }
    };
}

macro_rules! tagged_state_codec {
    ($ty:ty, $buf:ident, $bytes:ident, $cursor:ident {
        $($tag:literal => ($pattern:pat) => $encode:block => $decode:block),+ $(,)?
    }) => {
        impl BinaryEncode for $ty {
            fn encode(&self, $buf: &mut Vec<u8>) {
                match self {
                    $($pattern => { ($tag as u8).encode($buf); $encode },)+
                }
            }
        }
        impl BinaryDecode for $ty {
            fn decode($bytes: &[u8], $cursor: &mut usize) -> Option<Self> {
                match u8::decode($bytes, $cursor)? {
                    $($tag => $decode,)+
                    _ => None,
                }
            }
        }
    };
}
enum_codec!(ReceiverHint {
    0 => StringLiteral { member }, 1 => CallResult { callee, member }, 2 => ConstructorResult { callee, member },
    3 => Super { member }, 4 => VueSetupBinding, 5 => VueComponentTag, 6 => VueTypedPropMember { field_id },
    7 => VueSetupMacroCallable, 8 => VueSetupRuntimeCallable, 9 => TypeOnlyImport, 10 => HtmlClassicScriptSource,
    11 => ConfiguredTypedMember { origin, field_id }, 12 => ConfiguredMacroCallable { origin, producer },
    13 => ConfiguredReference { origin }, 14 => NamedRoute { origin, key }, 15 => TypedCallResult { value, member },
    16 => ValuePosition,
} => validate_receiver_hint);

struct_codecs! {
    crate::semantic::types::model::CallableParameter { name, type_expr, callback_params };
    crate::semantic::types::primitives::SourcePosition { line, column }; crate::semantic::types::model::CallSiteEvidence { position, receiver, arguments };
    crate::semantic::types::primitives::ObjectMember { name, position, target }; crate::semantic::types::model::BindingFact { name, position, value, conditional };
    crate::semantic::types::model::BranchJoinFact { name, position, value, conditional }; crate::semantic::types::model::FieldFact { name, position, value, conditional };
    crate::semantic::types::model::CollectionElementFact { name, position, element_type }; crate::semantic::types::framework_facts::ExtractionRuleOrigin { pack, rule };
    crate::semantic::types::framework_facts::ObjectOwnershipFact { origin, guard };
    crate::semantic::types::framework_facts::ComponentMacroFact { origin, role, callee, binding, position, annotation };
    crate::semantic::types::framework_facts::TemplateContextFact { origin, import_alias, target, target_path, keys, position };
    crate::semantic::types::framework_facts::ComponentConfigurationFact { origin, enabled, modules, callable_imports };
    crate::semantic::types::framework_facts::CallableImportConfiguration { enabled, scan }; crate::semantic::types::framework_facts::TypeOnlyImportFact { alias, position, guard_import };
    crate::semantic::types::framework_facts::GuardImportFact { alias, position }; crate::semantic::types::framework_facts::AnnotationReferenceFact { expression, position, value_query };
    crate::semantic::types::framework_facts::VueSlotFact { slot, binding, position, type_expr };
    crate::semantic::types::framework_facts::SymbolAttachmentFact { origin, position, source, target, relation };
    crate::semantic::types::framework_facts::FactoryResultFact { origin, position, binding, configured_module, members };
    crate::semantic::types::framework_facts::NamedBindingFact { origin, position, domain, key, role };
    crate::semantic::types::framework_facts::EndpointRequestFact { origin, position, url, method }; crate::semantic::relations::SemanticIdentity { scope, namespace, target, path };
    crate::semantic::relations::SemanticOccurrence { owner_id, line, column }; crate::semantic::relations::SemanticFact { pack, rule, identity, occurrence, expression, role };
    SemanticEntry { owner, line, qualname, state };
}

tuple_enum_codec!(crate::semantic::types::model::FrameworkFact {
    0 => SymbolAttachment(crate::semantic::types::framework_facts::SymbolAttachmentFact), 1 => FactoryResult(crate::semantic::types::framework_facts::FactoryResultFact),
    2 => NamedBinding(crate::semantic::types::framework_facts::NamedBindingFact), 3 => EndpointRequest(crate::semantic::types::framework_facts::EndpointRequestFact),
    4 => ComponentConfiguration(crate::semantic::types::framework_facts::ComponentConfigurationFact), 5 => RuleOrigin(crate::semantic::types::framework_facts::ExtractionRuleOrigin),
    6 => ComponentMacro(crate::semantic::types::framework_facts::ComponentMacroFact), 7 => CollectionElement(crate::semantic::types::model::CollectionElementFact),
    8 => VueSlot(crate::semantic::types::framework_facts::VueSlotFact), 9 => TemplateContext(crate::semantic::types::framework_facts::TemplateContextFact),
    10 => TypeOnlyImport(crate::semantic::types::framework_facts::TypeOnlyImportFact), 11 => AnnotationReference(crate::semantic::types::framework_facts::AnnotationReferenceFact),
});

struct_codecs! {
    crate::semantic::types::model::FrameworkScopeFacts {
        object_ownership,
        fact_limit_exceeded,
        async_return_type,
        return_value,
        return_position,
        alias_type,
        callable_signature,
        facts
    };
    crate::models::CallableFingerprints { node_id, statements };
}

impl BinaryEncode for crate::models::StatementFingerprint {
    fn encode(&self, out: &mut Vec<u8>) {
        self.hash.encode(out);
        self.line.encode(out);
        self.end_line.encode(out);
        self.token_count.encode(out);
    }
}

impl BinaryDecode for crate::models::StatementFingerprint {
    fn decode(input: &[u8], cursor: &mut usize) -> Option<Self> {
        let value = Self {
            hash: BinaryDecode::decode(input, cursor)?,
            skeleton_hash: 0,
            line: BinaryDecode::decode(input, cursor)?,
            end_line: BinaryDecode::decode(input, cursor)?,
            token_count: BinaryDecode::decode(input, cursor)?,
        };
        validate_statement_fingerprint(value)
    }
}
validated_struct_codec!(crate::semantic::types::model::CallableSignature {
    has_receiver, params, return_type
} => |value| value.valid().then_some(value));

enum_codec!(crate::semantic::types::primitives::TypeExpr { 0 => Named { name }, 1 => Applied { base, args }, 2 => Unknown, 3 => Range { item }, 4 => Array { item }, 5 => CallArguments { args }, 6 => Path { segments, args, reference, mutable } });
enum_codec!(crate::semantic::types::model::StaticArgument { 0 => String { value }, 1 => Unknown, 2 => Value { value } });
enum_codec!(crate::semantic::types::model::RustProjection { 0 => GenericCall, 1 => Array, 2 => Tuple, 3 => BranchJoin, 4 => Reference { mutable }, 5 => Dereference, 6 => Vector, 7 => Some, 8 => Ok, 9 => ClosureMap, 10 => ClosureAndThen, 11 => ClosureFilterMap, 12 => ClosureFlatMap, 13 => FlatMapItem, 14 => ClosureMapOr, 15 => ClosureRow, 16 => FilterEntryItem, 17 => IteratorItem, 18 => LocalKey, 19 => ErrorPayload, 20 => Index, 21 => ElementIndex, 22 => RangeSlice, 23 => GetRange, 24 => MapTrim, 25 => MapString, 26 => UnwrapOrStr, 27 => MapOrStr, 28 => MapAsStr, 29 => MapU64, 30 => MapI64, 31 => MapBool, 32 => MapPathStr, 33 => MapPathBuf, 34 => MapCloned, 35 => FilterMapOk, 36 => MapArray, 37 => MapObject, 38 => MapTomlTable, 39 => IdentitySome });
enum_codec!(crate::semantic::types::model::ValueExpr {
    0 => Annotated { type_expr }, 1 => Construct { callee }, 2 => Alias { name }, 3 => Call { callee, site },
    4 => Await { value }, 5 => LoopElement { iterable, body_end }, 6 => Scoped { value, body_end },
    7 => BranchJoin { alternatives }, 8 => Field { receiver, member }, 9 => Project { value, member },
    10 => Object { members, builtin_guard }, 11 => Unknown,
    12 => CallbackParam { callee, arg_index, param_index },
    13 => RustField { value, member },
    14 => RustProject { value, operation },
    15 => RustClosure,
} => |value| value.valid_call_sites(0).then_some(value));
enum_codec!(crate::semantic::types::primitives::ObjectMemberTarget { 0 => SameName, 1 => Alias { name } });
enum_codec!(crate::semantic::types::framework_facts::ComponentMacroRole { 0 => Props, 1 => Emits, 2 => Slots, 3 => Marker });
enum_codec!(crate::semantic::types::primitives::StaticString { 0 => Literal { value }, 1 => Unknown } => validate_static_string);
enum_codec!(crate::semantic::types::framework_facts::SymbolOperand { 0 => Node { id }, 1 => Name { expression }, 2 => Unknown });
enum_codec!(crate::semantic::types::framework_facts::AttachmentRelation { 0 => UsesModel, 1 => References });
enum_codec!(crate::semantic::types::framework_facts::NamedTargetKind { 0 => Object, 1 => Callable, 2 => ListenerScope });
enum_codec!(crate::semantic::types::framework_facts::NamedBindingRole {
    0 => Definition { target, target_kind }, 1 => RegistryDefinition { receiver, target }, 2 => Reference,
});
enum_codec!(crate::semantic::relations::SemanticTarget {
    0 => ProjectPathSuffix { prefix, language }, 1 => ImportedSymbol { language }, 2 => PythonSymbol { language },
});
enum_codec!(crate::semantic::relations::SemanticRelation { 0 => RendersTemplate, 1 => InjectsDependency, 2 => UsesModel, 3 => References });
enum_codec!(crate::semantic::relations::SemanticFactRole {
    0 => FileProvider { target }, 1 => CallToFile { import_owner, alias, module, export, relation },
    2 => ClassAttributeToFile { attribute, relation }, 3 => ClassAttributeToSymbol { attribute, relation },
});
validated_struct_codec!(crate::semantic::types::framework_facts::NamedDefinitionUncertainty {
    domain, key, origin
} => |value| value.valid().then_some(value));

fn validate_statement_fingerprint(
    value: crate::models::StatementFingerprint,
) -> Option<crate::models::StatementFingerprint> {
    (value.line > 0 && value.end_line >= value.line && value.token_count > 0).then_some(value)
}

fn validate_static_string(
    value: crate::semantic::types::primitives::StaticString,
) -> Option<crate::semantic::types::primitives::StaticString> {
    match &value {
        crate::semantic::types::primitives::StaticString::Literal { value }
            if value.is_empty() || value.len() > 256 || value.chars().any(char::is_control) =>
        {
            None
        }
        _ => Some(value),
    }
}
validated_struct_codec!(crate::semantic::types::model::ValueFlowFacts {
    bindings, branch_joins, immutable_initializers, return_type, fields, framework
} => |value| value.valid_for_cache().then_some(value));

tagged_state_codec!(FlowState, buf, bytes, cursor {
    0 => (FlowState::Valid { facts }) => {
        facts.encode(buf);
    } => {
        Some(FlowState::Valid {
            facts: Box::decode(bytes, cursor)?,
        })
    },
    1 => (FlowState::Invalid(value)) => { value.encode(buf); } => {
        Some(FlowState::Invalid(
            serde_json::Value::decode(bytes, cursor)?,
        ))
    },
});

tagged_state_codec!(SemanticState, buf, bytes, cursor {
    0 => (SemanticState::Valid { facts, .. }) => { facts.encode(buf); } => {
        Some(SemanticState::Valid {
            facts: Vec::decode(bytes, cursor)?, original: None,
        })
    },
    1 => (SemanticState::Invalid { original, error }) => {
        original.encode(buf);
        error.encode(buf);
    } => {
        Some(SemanticState::Invalid {
            original: serde_json::Value::decode(bytes, cursor)?,
            error: String::decode(bytes, cursor)?,
        })
    },
});

fn validate_receiver_hint(hint: ReceiverHint) -> Option<ReceiverHint> {
    if let ReceiverHint::TypedCallResult { value, member } = &hint {
        if !value.valid_call_sites(0)
            || member.is_empty()
            || member.len() > 4096
            || member.chars().any(char::is_control)
        {
            return None;
        }
    }
    Some(hint)
}

impl BinaryEncode for TypedFacts {
    fn encode(&self, buf: &mut Vec<u8>) {
        encode_items(self.facts.nodes.iter(), buf);
        encode_items(self.facts.edges.iter(), buf);
        encode_items(self.facts.references.iter(), buf);
        encode_items(self.facts.docs.iter(), buf);
        encode_items(self.facts.errors.iter(), buf);
        encode_items(self.facts.pending_flow_nodes.iter(), buf);
        self.facts.activation_signals.encode(buf);
        encode_items(self.facts.statement_fingerprints.iter(), buf);
        encode_items(self.flows.cache_entries(), buf);
        encode_items(self.flows.named_uncertainty_entries(), buf);
        encode_items(self.flows.named_uncertainty_faults(), buf);
        encode_items(self.facts.semantic.entries(), buf);
    }
}
impl BinaryDecode for TypedFacts {
    fn decode(bytes: &[u8], cursor: &mut usize) -> Option<Self> {
        let mut facts = Facts {
            nodes: Vec::decode(bytes, cursor)?,
            edges: Vec::decode(bytes, cursor)?,
            references: Vec::decode(bytes, cursor)?,
            docs: Vec::decode(bytes, cursor)?,
            errors: Vec::decode(bytes, cursor)?,
            pending_flow_nodes: Vec::decode(bytes, cursor)?,
            activation_signals:
                crate::languages::manifests::semantic::FileActivationSignals::decode(bytes, cursor)?,
            statement_fingerprints: Vec::decode(bytes, cursor)?,
            ..Default::default()
        };
        let mut flows = FlowStore::default();
        for (owner, state) in Vec::<(String, FlowState)>::decode(bytes, cursor)? {
            flows.restore_cache_entry(owner, Some(state), Vec::new(), false);
        }
        for (owner, uncertainties) in Vec::<(
            String,
            Vec<crate::semantic::types::framework_facts::NamedDefinitionUncertainty>,
        )>::decode(bytes, cursor)?
        {
            flows.restore_cache_entry(owner, None, uncertainties, false);
        }
        for owner in Vec::<String>::decode(bytes, cursor)? {
            flows.restore_cache_entry(owner, None, Vec::new(), true);
        }
        for (index, entry) in Vec::<(usize, SemanticEntry)>::decode(bytes, cursor)? {
            facts.semantic.restore_cache_entry(index, entry);
        }
        facts.semantic.mark_complete();
        Some(Self { facts, flows })
    }
}

pub(crate) fn encode_references(references: &[Reference], buf: &mut Vec<u8>) {
    references.encode(buf);
}

#[cfg(test)]
mod tests {
    use super::{BinaryDecode, BinaryEncode};
    use crate::models::facts::Facts;
    use crate::semantic::typed_facts::bundle::TypedFacts;
    use crate::semantic::typed_facts::{decode_facts, encode_facts};

    #[test]
    fn rust_type_variants_roundtrip_through_binary_and_json() {
        use crate::semantic::types::primitives::TypeExpr;
        let item = TypeExpr::Named {
            name: "Item".into(),
        };
        for expected in [
            TypeExpr::Range {
                item: Box::new(item.clone()),
            },
            TypeExpr::Array {
                item: Box::new(item.clone()),
            },
            TypeExpr::CallArguments { args: vec![item] },
        ] {
            let mut encoded = Vec::new();
            expected.encode(&mut encoded);
            assert_eq!(TypeExpr::decode(&encoded, &mut 0), Some(expected.clone()));
            let json = serde_json::to_value(&expected).unwrap();
            assert_eq!(serde_json::from_value::<TypeExpr>(json).unwrap(), expected);
        }
        let source = crate::semantic::types::model::ValueExpr::Alias {
            name: "receiver".into(),
        };
        for value in [
            crate::semantic::types::model::ValueExpr::RustField {
                value: Box::new(source.clone()),
                member: "field".into(),
            },
            crate::semantic::types::model::ValueExpr::RustProject {
                value: Box::new(source),
                operation: crate::semantic::types::model::RustProjection::Reference {
                    mutable: true,
                },
            },
        ] {
            let mut encoded = Vec::new();
            value.encode(&mut encoded);
            assert_eq!(
                crate::semantic::types::model::ValueExpr::decode(&encoded, &mut 0),
                Some(value.clone())
            );
            let json = serde_json::to_value(&value).unwrap();
            assert_eq!(
                serde_json::from_value::<crate::semantic::types::model::ValueExpr>(json).unwrap(),
                value
            );
        }
        use crate::semantic::types::model::RustProjection;
        for operation in [
            RustProjection::ClosureMap,
            RustProjection::ClosureAndThen,
            RustProjection::ClosureFilterMap,
            RustProjection::ClosureFlatMap,
            RustProjection::FlatMapItem,
            RustProjection::ClosureMapOr,
            RustProjection::ClosureRow,
            RustProjection::FilterEntryItem,
            RustProjection::IteratorItem,
            RustProjection::LocalKey,
            RustProjection::ErrorPayload,
            RustProjection::Index,
            RustProjection::ElementIndex,
            RustProjection::RangeSlice,
            RustProjection::GetRange,
            RustProjection::MapTrim,
            RustProjection::MapString,
            RustProjection::UnwrapOrStr,
            RustProjection::MapOrStr,
            RustProjection::MapAsStr,
            RustProjection::MapU64,
            RustProjection::MapI64,
            RustProjection::MapBool,
            RustProjection::MapPathStr,
            RustProjection::MapPathBuf,
            RustProjection::MapCloned,
            RustProjection::FilterMapOk,
            RustProjection::MapArray,
            RustProjection::MapObject,
            RustProjection::MapTomlTable,
            RustProjection::IdentitySome,
        ] {
            let mut encoded = Vec::new();
            operation.encode(&mut encoded);
            assert_eq!(RustProjection::decode(&encoded, &mut 0), Some(operation));
            let json = serde_json::to_value(operation).unwrap();
            assert_eq!(
                serde_json::from_value::<RustProjection>(json).unwrap(),
                operation
            );
        }
    }

    #[test]
    fn activation_signals_roundtrip_both_tabled_and_untabled_binary_codecs() {
        let mut facts = Facts::default();
        facts
            .activation_signals
            .syntax_attributes
            .insert("x-data".into());
        facts
            .activation_signals
            .syntax_attributes
            .insert("x-on:click".into());
        let expected = facts.activation_signals.clone();
        let typed = TypedFacts::from_public(facts);

        // Untabled BinaryEncode / BinaryDecode fallback codec.
        let mut raw = Vec::new();
        typed.encode(&mut raw);
        let mut raw_cursor = 0;
        let decoded_raw = TypedFacts::decode(&raw, &mut raw_cursor).expect("decode untabled");
        assert_eq!(decoded_raw.facts.activation_signals, expected);

        // String-tabled encode_facts / decode_facts codec.
        let encoded = encode_facts(&typed).expect("encode_facts");
        let decoded_tabled = decode_facts(&encoded).expect("decode_facts");
        assert_eq!(decoded_tabled.facts.activation_signals, expected);
    }

    #[test]
    fn binary_bool_decoder_rejects_noncanonical_values() {
        for (encoded, expected) in [
            (0, Some(false)),
            (1, Some(true)),
            (2, None),
            (u8::MAX, None),
        ] {
            let mut cursor = 0;
            let decoded = <bool as BinaryDecode>::decode(&[encoded], &mut cursor);
            assert_eq!(decoded, expected);
        }
    }

    #[test]
    fn catalog_reference_decoding_round_trips_binary_json_and_concat_frames() {
        use crate::models::{tags, Node, Reference};
        use serde_json::json;

        let mut facts = TypedFacts::default();
        facts.facts.push_reference(Reference {
            source: "owner".into(),
            expression: "callee".into(),
            kind: "calls".into(),
            line: 1,
            column: 0,
            alias: None,
            module: None,
            dynamic: false,
            receiver_hint: None,
            in_loop: false,
        });
        facts.facts.push_node(Node {
            native_semantic: None,
            id: "fn:src/lib.rs:hello".into(),
            kind: tags::NodeKind::Function,
            name: "hello".into(),
            qualname: "crate::hello".into(),
            path: "src/lib.rs".into(),
            line: 10,
            end_line: 20,
            is_test: false,
            language: tags::LanguageId::Rust,
            generated: false,
            details: json!({"async": true}),
        });

        let mut raw = Vec::new();
        super::encode_references(&facts.references, &mut raw);
        let encoded = zstd::stream::encode_all(raw.as_slice(), 1).unwrap();
        assert!(std::panic::catch_unwind(|| {
            crate::semantic::typed_facts::decode_catalog_references(
                &encoded[..encoded.len() - 1],
                &[],
            )
        })
        .is_err());
        for encoded in [
            encoded,
            zstd::stream::encode_all(serde_json::to_vec(&facts.references).unwrap().as_slice(), 1)
                .unwrap(),
            [
                zstd::stream::encode_all(&raw[..2], 1).unwrap(),
                zstd::stream::encode_all(&raw[2..], 1).unwrap(),
            ]
            .concat(),
        ] {
            assert_eq!(
                serde_json::to_value(crate::semantic::typed_facts::decode_catalog_references(
                    &encoded,
                    &[]
                ))
                .unwrap(),
                serde_json::to_value(&facts.references).unwrap()
            );
        }
    }
}
