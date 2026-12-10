use std::collections::BTreeMap;

use cedar_policy::{EntityId, EntityNamespace, SchemaFragment, SchemaWarning};
use magnus::{
    function, method,
    scan_args::{get_kwargs, scan_args},
    Error, Module, Object, RArray, RHash, RModule, Ruby, Value,
};

use crate::{
    error::{PARSE_ERROR, SCHEMA_ERROR},
    json,
    schema::SchemaWarningWrapper,
    stack::with_parser_stack,
};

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

    // Cedar takes no annotations on the empty namespace, so a namespace must be named.
    fn namespace_annotations(
        ruby: &Ruby,
        rb_self: &Self,
        namespace: String,
    ) -> Result<Option<BTreeMap<String, String>>, Error> {
        let namespace = parse_namespace(ruby, &namespace)?;
        Ok(rb_self
            .fragment
            .namespace_annotations(namespace)
            .map(collect_annotations))
    }

    fn entity_type_annotations(
        ruby: &Ruby,
        rb_self: &Self,
        args: &[Value],
    ) -> Result<Option<BTreeMap<String, String>>, Error> {
        let (name, namespace) = name_in_namespace(ruby, args)?;
        Ok(rb_self
            .fragment
            .entity_type_annotations(namespace, &name)
            .map(collect_annotations))
    }

    fn common_type_annotations(
        ruby: &Ruby,
        rb_self: &Self,
        args: &[Value],
    ) -> Result<Option<BTreeMap<String, String>>, Error> {
        let (name, namespace) = name_in_namespace(ruby, args)?;
        Ok(rb_self
            .fragment
            .common_type_annotations(namespace, &name)
            .map(collect_annotations))
    }

    fn action_annotations(
        ruby: &Ruby,
        rb_self: &Self,
        args: &[Value],
    ) -> Result<Option<BTreeMap<String, String>>, Error> {
        let (id, namespace) = name_in_namespace(ruby, args)?;
        Ok(rb_self
            .fragment
            .action_annotations(namespace, &EntityId::new(id))
            .map(collect_annotations))
    }
}

impl From<&RSchemaFragment> for SchemaFragment {
    fn from(fragment: &RSchemaFragment) -> Self {
        fragment.fragment.clone()
    }
}

/// Reads `(name, namespace: nil)`, the way each declaration's annotations are looked up;
/// `None` stands for the empty namespace.
fn name_in_namespace(
    ruby: &Ruby,
    args: &[Value],
) -> Result<(String, Option<EntityNamespace>), Error> {
    let args = scan_args::<(String,), (), (), (), RHash, ()>(args)?;
    let (name,) = args.required;
    let kwargs =
        get_kwargs::<_, (), (Option<Option<String>>,), ()>(args.keywords, &[], &["namespace"])?;
    let namespace = kwargs
        .optional
        .0
        .flatten()
        .map(|namespace| parse_namespace(ruby, &namespace))
        .transpose()?;
    Ok((name, namespace))
}

/// Cedar takes a namespace already parsed, so a name that cannot be one fails to parse.
fn parse_namespace(ruby: &Ruby, namespace: &str) -> Result<EntityNamespace, Error> {
    with_parser_stack(|| {
        namespace
            .parse::<EntityNamespace>()
            .map_err(|e| e.to_string())
    })
    .map_err(|message| Error::new(ruby.get_inner(&PARSE_ERROR), message))
}

fn collect_annotations<'a>(
    annotations: impl Iterator<Item = (&'a str, &'a str)>,
) -> BTreeMap<String, String> {
    annotations
        .map(|(key, value)| (key.to_string(), value.to_string()))
        .collect()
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
    class.define_method(
        "namespace_annotations",
        method!(RSchemaFragment::namespace_annotations, 1),
    )?;
    class.define_method(
        "entity_type_annotations",
        method!(RSchemaFragment::entity_type_annotations, -1),
    )?;
    class.define_method(
        "common_type_annotations",
        method!(RSchemaFragment::common_type_annotations, -1),
    )?;
    class.define_method(
        "action_annotations",
        method!(RSchemaFragment::action_annotations, -1),
    )?;

    Ok(())
}
