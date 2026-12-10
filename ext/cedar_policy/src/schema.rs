use std::collections::{BTreeMap, BTreeSet};

use cedar_policy::{EntityTypeName, EntityUid, Schema, SchemaFragment, SchemaWarning};
use magnus::{
    function, method,
    value::{Lazy, ReprValue},
    Error, IntoValue, KwArgs, Module, Object, RArray, RClass, RModule, Ruby, TryConvert, Value,
};

use crate::{
    entity_uid::{to_euid_value, EntityUidWrapper},
    error::{ENTITIES_ERROR, SCHEMA_ERROR},
    schema_fragment::RSchemaFragment,
    stack::with_parser_stack,
    utils::new_diagnostic,
    CEDAR_POLICY,
};

static ENTITY: Lazy<RClass> =
    Lazy::new(|ruby| ruby.get_inner(&CEDAR_POLICY).const_get("Entity").unwrap());

static ENTITIES: Lazy<RClass> =
    Lazy::new(|ruby| ruby.get_inner(&CEDAR_POLICY).const_get("Entities").unwrap());

static SCHEMA_WARNING: Lazy<RClass> = Lazy::new(|ruby| {
    ruby.get_inner(&CEDAR_POLICY)
        .const_get("SchemaWarning")
        .unwrap()
});

#[magnus::wrap(class = "CedarPolicy::Schema")]
pub struct RSchema {
    schema: Schema,
    warnings: Vec<SchemaWarning>,
}

impl RSchema {
    fn new(ruby: &Ruby, schema: String) -> Result<Self, Error> {
        with_parser_stack(|| {
            Schema::from_cedarschema_str(&schema)
                .map(|(schema, warnings)| Self {
                    schema,
                    warnings: warnings.collect(),
                })
                .map_err(|e| e.to_string())
        })
        .map_err(|message| Error::new(ruby.get_inner(&SCHEMA_ERROR), message))
    }

    // Cedar reports warnings only for the Cedar schema format.
    fn from_json(ruby: &Ruby, json: String) -> Result<Self, Error> {
        with_parser_stack(|| Schema::from_json_str(&json).map_err(|e| e.to_string()))
            .map(|schema| Self {
                schema,
                warnings: Vec::new(),
            })
            .map_err(|message| Error::new(ruby.get_inner(&SCHEMA_ERROR), message))
    }

    /// The fragments may refer to the types one another declares. Cedar reports no warnings
    /// when it joins them; each fragment reports its own.
    fn from_fragments(ruby: &Ruby, fragments: RArray) -> Result<Self, Error> {
        let fragments = fragments
            .into_iter()
            .map(|fragment| <&RSchemaFragment>::try_convert(fragment).map(SchemaFragment::from))
            .collect::<Result<Vec<_>, _>>()?;

        with_parser_stack(|| Schema::from_schema_fragments(fragments).map_err(|e| e.to_string()))
            .map(|schema| Self {
                schema,
                warnings: Vec::new(),
            })
            .map_err(|message| Error::new(ruby.get_inner(&SCHEMA_ERROR), message))
    }

    fn warnings(ruby: &Ruby, rb_self: &Self) -> RArray {
        ruby.ary_from_iter(rb_self.warnings.iter().map(SchemaWarningWrapper))
    }

    fn actions(ruby: &Ruby, rb_self: &Self) -> RArray {
        euid_array(ruby, rb_self.schema.actions())
    }

    fn action_groups(ruby: &Ruby, rb_self: &Self) -> RArray {
        euid_array(ruby, rb_self.schema.action_groups())
    }

    fn entity_types(ruby: &Ruby, rb_self: &Self) -> RArray {
        type_array(ruby, rb_self.schema.entity_types())
    }

    /// An entity for each action, whose parents are every action group it is in, those the
    /// groups it is in are in included, as Cedar builds them for the authorizer.
    fn action_entities(ruby: &Ruby, rb_self: &Self) -> Result<Value, Error> {
        let entities = rb_self
            .schema
            .action_entities()
            .map_err(|e| Error::new(ruby.get_inner(&ENTITIES_ERROR), e.to_string()))?;
        let uids: Vec<EntityUid> = entities.iter().map(|entity| entity.uid()).collect();

        let list = ruby.ary_new_capa(uids.len());
        for uid in sorted(uids.iter()) {
            let parents = euid_array(ruby, entities.ancestors(uid).into_iter().flatten());
            let kwargs = ruby.hash_new();
            kwargs.aset(ruby.to_symbol("parents"), parents)?;
            let entity: Value = ruby
                .get_inner(&ENTITY)
                .funcall("new", (to_euid_value(uid), KwArgs(kwargs)))?;
            list.push(entity)?;
        }
        ruby.get_inner(&ENTITIES).funcall("new", (list,))
    }

    fn principals_for_action(
        ruby: &Ruby,
        rb_self: &Self,
        action: EntityUidWrapper,
    ) -> Option<RArray> {
        let action: EntityUid = action.into();
        rb_self
            .schema
            .principals_for_action(&action)
            .map(|types| type_array(ruby, types))
    }

    fn resources_for_action(
        ruby: &Ruby,
        rb_self: &Self,
        action: EntityUidWrapper,
    ) -> Option<RArray> {
        let action: EntityUid = action.into();
        rb_self
            .schema
            .resources_for_action(&action)
            .map(|types| type_array(ruby, types))
    }
}

/// Cedar keeps entity IDs in hash maps and sets, so they are sorted to read the same each time.
fn euid_array<'a>(ruby: &Ruby, uids: impl Iterator<Item = &'a EntityUid>) -> RArray {
    ruby.ary_from_iter(sorted(uids).map(to_euid_value))
}

/// Entity IDs by their type and then their ID, as they read.
fn sorted<'a>(uids: impl Iterator<Item = &'a EntityUid>) -> impl Iterator<Item = &'a EntityUid> {
    uids.map(|uid| ((uid.type_name().to_string(), uid.id().unescaped()), uid))
        .collect::<BTreeMap<_, _>>()
        .into_values()
}

/// Entity type names, sorted as `euid_array` sorts, since Cedar keeps them in hash maps and sets.
fn type_array<'a>(ruby: &Ruby, types: impl Iterator<Item = &'a EntityTypeName>) -> RArray {
    let types: BTreeSet<_> = types.map(ToString::to_string).collect();
    ruby.ary_from_iter(types)
}

impl<'a> From<&'a RSchema> for &'a Schema {
    fn from(schema: &'a RSchema) -> Self {
        &schema.schema
    }
}

pub struct SchemaWarningWrapper<'a>(pub &'a SchemaWarning);

impl IntoValue for SchemaWarningWrapper<'_> {
    fn into_value_with(self, handle: &Ruby) -> Value {
        new_diagnostic(
            handle,
            handle.get_inner(&SCHEMA_WARNING),
            &[("@message", self.0.to_string())],
        )
    }
}

pub fn init(ruby: &Ruby, module: &RModule) -> Result<(), Error> {
    let class = module.define_class("Schema", ruby.class_object())?;
    class.define_singleton_method("new", function!(RSchema::new, 1))?;
    class.define_singleton_method("from_json", function!(RSchema::from_json, 1))?;
    class.define_singleton_method("from_fragments", function!(RSchema::from_fragments, 1))?;
    // Also named after Cedar's Rust API.
    class.define_singleton_method(
        "from_schema_fragments",
        function!(RSchema::from_fragments, 1),
    )?;
    class.define_method("warnings", method!(RSchema::warnings, 0))?;
    class.define_method("actions", method!(RSchema::actions, 0))?;
    class.define_method("action_groups", method!(RSchema::action_groups, 0))?;
    class.define_method("entity_types", method!(RSchema::entity_types, 0))?;
    class.define_method("action_entities", method!(RSchema::action_entities, 0))?;
    class.define_method(
        "principals_for_action",
        method!(RSchema::principals_for_action, 1),
    )?;
    class.define_method(
        "resources_for_action",
        method!(RSchema::resources_for_action, 1),
    )?;

    Ok(())
}
