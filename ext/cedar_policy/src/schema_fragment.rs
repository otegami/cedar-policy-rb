use cedar_policy::{SchemaFragment, SchemaWarning};
use magnus::{function, method, Error, Module, Object, RArray, RModule, Ruby, Value};

use crate::{error::SCHEMA_ERROR, json, schema::SchemaWarningWrapper, stack::with_parser_stack};

/// A part of a schema, which may refer to types another part declares.
#[magnus::wrap(class = "CedarPolicy::SchemaFragment")]
pub struct RSchemaFragment {
    fragment: SchemaFragment,
    warnings: Vec<SchemaWarning>,
}

impl RSchemaFragment {
    fn new(ruby: &Ruby, source: String) -> Result<Self, Error> {
        with_parser_stack(|| {
            SchemaFragment::from_cedarschema_str(&source)
                .map(|(fragment, warnings)| Self {
                    fragment,
                    warnings: warnings.collect(),
                })
                .map_err(|e| e.to_string())
        })
        .map_err(|message| Error::new(ruby.get_inner(&SCHEMA_ERROR), message))
    }

    // Cedar reports warnings only for the Cedar schema format.
    fn from_json(ruby: &Ruby, json: String) -> Result<Self, Error> {
        with_parser_stack(|| SchemaFragment::from_json_str(&json).map_err(|e| e.to_string()))
            .map(|fragment| Self {
                fragment,
                warnings: Vec::new(),
            })
            .map_err(|message| Error::new(ruby.get_inner(&SCHEMA_ERROR), message))
    }

    fn warnings(ruby: &Ruby, rb_self: &Self) -> RArray {
        ruby.ary_from_iter(rb_self.warnings.iter().map(SchemaWarningWrapper))
    }

    /// The namespaces the fragment declares, with `nil` for the empty one.
    fn namespaces(&self) -> Vec<Option<String>> {
        self.fragment
            .namespaces()
            .map(|namespace| namespace.map(|namespace| namespace.to_string()))
            .collect()
    }

    fn to_cedar(ruby: &Ruby, rb_self: &Self) -> Result<String, Error> {
        with_parser_stack(|| rb_self.fragment.to_cedarschema().map_err(|e| e.to_string()))
            .map_err(|message| Error::new(ruby.get_inner(&SCHEMA_ERROR), message))
    }

    fn as_json(ruby: &Ruby, rb_self: &Self, _args: &[Value]) -> Result<Value, Error> {
        let json =
            with_parser_stack(|| rb_self.fragment.to_json_string().map_err(|e| e.to_string()))
                .map_err(|message| Error::new(ruby.get_inner(&SCHEMA_ERROR), message))?;
        json::load(ruby, &json)
    }
}

impl From<&RSchemaFragment> for SchemaFragment {
    fn from(fragment: &RSchemaFragment) -> Self {
        fragment.fragment.clone()
    }
}

pub fn init(ruby: &Ruby, module: &RModule) -> Result<(), Error> {
    let class = module.define_class("SchemaFragment", ruby.class_object())?;
    class.define_singleton_method("new", function!(RSchemaFragment::new, 1))?;
    class.define_singleton_method("from_json", function!(RSchemaFragment::from_json, 1))?;
    json::include_serializable(ruby, class)?;
    class.define_method("as_json", method!(RSchemaFragment::as_json, -1))?;
    class.define_method("warnings", method!(RSchemaFragment::warnings, 0))?;
    class.define_method("namespaces", method!(RSchemaFragment::namespaces, 0))?;
    class.define_method("to_cedar", method!(RSchemaFragment::to_cedar, 0))?;
    // Also named after Cedar's Rust API.
    class.define_method("to_cedarschema", method!(RSchemaFragment::to_cedar, 0))?;

    Ok(())
}
