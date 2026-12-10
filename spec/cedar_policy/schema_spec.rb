# frozen_string_literal: true

RSpec.describe CedarPolicy::Schema do
  it("returns warnings as plain objects") { expect(CedarPolicy::SchemaWarning).not_to be < Exception }

  describe ".new" do
    subject(:schema) { CedarPolicy::Schema.new(text) }

    let(:text) { "entity User; action view appliesTo { principal: [User], resource: [User] };" }

    it { is_expected.to be_a(CedarPolicy::Schema) }
    it { is_expected.not_to eq(CedarPolicy::Schema.new(text)) }
    it { is_expected.to have_attributes(warnings: []) }

    context "when a name shadows a builtin" do
      let(:text) { "entity decimal;" }

      it "returns the warning" do
        expect(schema.warnings).to contain_exactly(
          an_instance_of(CedarPolicy::SchemaWarning).and(have_attributes(message: /`decimal` shadows a builtin/))
        )
      end
    end

    context "when the schema is invalid" do
      let(:text) { "entity" }

      it { expect { schema }.to raise_error(CedarPolicy::SchemaError, /error parsing schema/) }
    end

    context "when the schema refers to an undeclared type" do
      let(:text) { "entity User { owner: Admin };" }

      it { expect { schema }.to raise_error(CedarPolicy::SchemaError, /failed to resolve type: Admin/) }
    end

    context "when the schema is not a String" do
      let(:text) { 1 }

      it { expect { schema }.to raise_error(TypeError, /into String/) }
    end

    context "when a deeply nested schema is parsed inside a Fiber" do
      let(:text) { "entity User { a: #{"{ a: " * 200}Long#{" }" * 200} };" }

      it { expect(Fiber.new { schema }.resume).to be_a(CedarPolicy::Schema) }
    end
  end

  describe ".from_fragments" do
    subject(:schema) { CedarPolicy::Schema.from_fragments(fragments) }

    let(:entities) { CedarPolicy::SchemaFragment.new("entity User; entity Company; type Reach = { reach: String };") }
    let(:actions) do
      CedarPolicy::SchemaFragment.new("action grant appliesTo { principal: User, resource: Company, context: Reach };")
    end
    let(:fragments) { [entities, actions] }

    it("joins the fragments in one schema") { expect(schema.entity_types).to eq(%w[Company User]) }
    it { expect(schema.actions).to eq([CedarPolicy::EntityUid.new("Action", "grant")]) }
    it { is_expected.to have_attributes(warnings: []) }

    it "is also named after Cedar's Rust API" do
      expect(CedarPolicy::Schema.from_schema_fragments(fragments).actions).to eq(schema.actions)
    end

    context "when the fragments come in another order" do
      let(:fragments) { [actions, entities] }

      it { expect(schema.actions).to eq([CedarPolicy::EntityUid.new("Action", "grant")]) }
    end

    context "when no fragment declares a type one refers to" do
      let(:fragments) { [actions] }

      it { expect { schema }.to raise_error(CedarPolicy::SchemaError, /failed to resolve type: Reach/) }
    end

    context "when two fragments declare the same type" do
      let(:fragments) { [entities, entities] }

      it { expect { schema }.to raise_error(CedarPolicy::SchemaError, /duplicate (entity|common) type/) }
    end

    context "when a fragment warns" do
      let(:shadowing) { CedarPolicy::SchemaFragment.new("entity decimal;") }
      let(:fragments) { [entities, shadowing] }

      it("reports no warnings, as Cedar joins them") { is_expected.to have_attributes(warnings: []) }

      it "leaves the fragment to report its own" do
        expect(shadowing.warnings).to contain_exactly(have_attributes(message: /`decimal` shadows a builtin/))
      end
    end

    context "when a fragment is not a SchemaFragment" do
      let(:fragments) { ["entity User;"] }

      it { expect { schema }.to raise_error(TypeError, /into CedarPolicy::SchemaFragment/) }
    end
  end

  describe "the declarations" do
    subject(:schema) { CedarPolicy::Schema.new(text) }

    let(:text) do
      <<~SCHEMA
        entity Group enum ["admin", "credit"];
        entity User in [Group];
        entity Doc, Folder;
        action "kcom_staff:admin";
        action "kcom_staff:credit" in ["kcom_staff:admin"];
        action grant, revoke in ["kcom_staff:credit"]
          appliesTo { principal: [User, Group], resource: [Folder, Doc] };
        namespace Billing { entity Invoice; action pay appliesTo { principal: Invoice, resource: Invoice }; }
      SCHEMA
    end

    let(:grant) { CedarPolicy::EntityUid.new("Action", "grant") }

    it "lists the actions, action groups included, sorted" do
      expect(schema.actions).to eq([
                                     CedarPolicy::EntityUid.new("Action", "grant"),
                                     CedarPolicy::EntityUid.new("Action", "kcom_staff:admin"),
                                     CedarPolicy::EntityUid.new("Action", "kcom_staff:credit"),
                                     CedarPolicy::EntityUid.new("Action", "revoke"),
                                     CedarPolicy::EntityUid.new("Billing::Action", "pay")
                                   ])
    end

    it "lists the action groups, the actions that others are in" do
      expect(schema.action_groups).to eq([
                                           CedarPolicy::EntityUid.new("Action", "kcom_staff:admin"),
                                           CedarPolicy::EntityUid.new("Action", "kcom_staff:credit")
                                         ])
    end

    it { expect(schema.entity_types).to eq(%w[Billing::Invoice Doc Folder Group User]) }
    it { expect(schema.principals_for_action(grant)).to eq(%w[Group User]) }
    it { expect(schema.resources_for_action(grant)).to eq(%w[Doc Folder]) }
    it { expect(schema.principals_for_action({ type: "Billing::Action", id: "pay" })).to eq(%w[Billing::Invoice]) }

    context "when the action applies to nothing" do
      let(:group) { CedarPolicy::EntityUid.new("Action", "kcom_staff:admin") }

      it { expect(schema.principals_for_action(group)).to eq([]) }
      it { expect(schema.resources_for_action(group)).to eq([]) }
    end

    context "when the schema does not declare the action" do
      let(:action) { CedarPolicy::EntityUid.new("Action", "delete") }

      it { expect(schema.principals_for_action(action)).to be_nil }
      it { expect(schema.resources_for_action(action)).to be_nil }
    end

    context "when the action is not an entity ID" do
      it { expect { schema.principals_for_action("grant") }.to raise_error(ArgumentError, /into EntityUid/) }
    end
  end

  describe "#action_entities" do
    subject(:entities) { CedarPolicy::Schema.new(text).action_entities }

    let(:text) do
      <<~SCHEMA
        entity User;
        action "kcom_staff:admin", "kcom_staff:sales";
        action "kcom_staff:credit" in ["kcom_staff:admin", "kcom_staff:sales"];
        action "feature:credit:write" in ["kcom_staff:credit"];
        action grant in ["feature:credit:write"] appliesTo { principal: User, resource: User };
        action view appliesTo { principal: User, resource: User };
      SCHEMA
    end

    let(:sales) { CedarPolicy::EntityUid.new("Action", "kcom_staff:sales") }
    let(:grant) { CedarPolicy::EntityUid.new("Action", "grant") }

    def action(id) = CedarPolicy::EntityUid.new("Action", id)

    it { is_expected.to be_a(CedarPolicy::Entities) }
    it { is_expected.to have_attributes(schema: nil) }

    it "has an entity for each action, sorted" do
      expect(entities.map(&:uid)).to eq(%w[feature:credit:write grant kcom_staff:admin kcom_staff:credit
                                           kcom_staff:sales view].map { |id| action(id) })
    end

    it "makes every group an action is in a parent, those the groups are in included" do
      expect(entities.find { |entity| entity.uid == grant }.parents).to contain_exactly(
        action("feature:credit:write"), action("kcom_staff:credit"), action("kcom_staff:admin"), sales
      )
    end

    it("leaves an action in no group without parents") do
      expect(entities.find { |entity| entity.uid == action("view") }.parents).to be_empty
    end

    it "tells the actions a group holds" do
      held = entities.select { |entity| entity.parents.include?(sales) }.map(&:uid)
      expect(held).to eq([action("feature:credit:write"), grant, action("kcom_staff:credit")])
    end

    it "lets action in match a group without a schema" do
      policy_set = CedarPolicy::PolicySet.new('permit(principal, action in Action::"kcom_staff:sales", resource);')
      request = CedarPolicy::Request.new({ type: "User", id: "1" }, grant, { type: "User", id: "1" }, {})
      expect(CedarPolicy::Authorizer.new.authorized?(request, policy_set, entities)).to be(true)
    end
  end

  describe ".from_json" do
    subject(:schema) { CedarPolicy::Schema.from_json(json) }

    let(:json) { JSON.generate({ "" => { entityTypes: { User: {} }, actions: {} } }) }

    it { is_expected.to be_a(CedarPolicy::Schema) }
    it { is_expected.to have_attributes(warnings: []) }

    context "when the JSON is invalid" do
      let(:json) { "{" }

      it { expect { schema }.to raise_error(CedarPolicy::SchemaError) }
    end
  end
end
