# frozen_string_literal: true

RSpec.describe CedarPolicy::SchemaFragment do
  subject(:fragment) { CedarPolicy::SchemaFragment.new(text) }

  let(:text) do
    <<~SCHEMA
      @doc("Who works on Kutikomi")
      namespace Staff {
        @doc("What a member can do")
        entity Group enum ["admin", "credit"];
        entity User in [Group];
        @doc("Where a policy reaches")
        type Reach = { reach: String };
        @doc("Grant credits")
        @audited
        action grant appliesTo { principal: User, resource: Company, context: Reach };
      }
      entity Company;
    SCHEMA
  end

  describe ".new" do
    it { is_expected.to be_a(CedarPolicy::SchemaFragment) }
    it { is_expected.to have_attributes(warnings: []) }

    context "when the fragment refers to a type another fragment declares" do
      let(:text) { "action grant appliesTo { principal: User, resource: Company };" }

      it { is_expected.to be_a(CedarPolicy::SchemaFragment) }
    end

    context "when a name shadows a builtin" do
      let(:text) { "entity decimal;" }

      it "returns the warning" do
        expect(fragment.warnings).to contain_exactly(
          an_instance_of(CedarPolicy::SchemaWarning).and(have_attributes(message: /`decimal` shadows a builtin/))
        )
      end
    end

    context "when the fragment does not parse" do
      let(:text) { "entity" }

      it { expect { fragment }.to raise_error(CedarPolicy::SchemaError, /error parsing schema/) }
    end

    context "when the fragment is not a String" do
      let(:text) { 1 }

      it { expect { fragment }.to raise_error(TypeError, /into String/) }
    end

    context "when a deeply nested fragment is parsed inside a Fiber" do
      let(:text) { "entity User { a: #{"{ a: " * 200}Long#{" }" * 200} };" }

      it { expect(Fiber.new { fragment }.resume).to be_a(CedarPolicy::SchemaFragment) }
    end
  end

  describe ".from_json" do
    subject(:fragment) { CedarPolicy::SchemaFragment.from_json(json) }

    let(:json) { JSON.generate({ "" => { entityTypes: { User: { annotations: { doc: "A user" } } }, actions: {} } }) }

    it { is_expected.to have_attributes(warnings: []) }
    it { expect(fragment.to_cedar).to include('@doc("A user")') }
    it { expect(fragment.entity_type_annotations("User")).to eq("doc" => "A user") }

    context "when the JSON is invalid" do
      let(:json) { "{" }

      it { expect { fragment }.to raise_error(CedarPolicy::SchemaError) }
    end
  end

  describe "#namespaces" do
    it("answers the empty namespace as nil") { expect(fragment.namespaces).to contain_exactly(nil, "Staff") }
  end

  describe "the annotations" do
    it { expect(fragment.namespace_annotations("Staff")).to eq("doc" => "Who works on Kutikomi") }
    it { expect(fragment.entity_type_annotations("Group", namespace: "Staff")).to eq("doc" => "What a member can do") }
    it {
      expect(fragment.common_type_annotations("Reach", namespace: "Staff")).to eq("doc" => "Where a policy reaches")
    }
    it {
      expect(fragment.action_annotations("grant", namespace: "Staff")).to eq("doc" => "Grant credits", "audited" => "")
    }

    it("answers an empty Hash for a declaration without any") do
      expect(fragment.entity_type_annotations("Company")).to eq({})
    end

    it("looks a name up in the empty namespace by default") do
      expect(fragment.entity_type_annotations("Group")).to be_nil
    end

    it("takes nil for the empty namespace") do
      expect(fragment.entity_type_annotations("Company", namespace: nil)).to eq({})
    end

    it("answers nil for a name not declared") {
      expect(fragment.action_annotations("revoke", namespace: "Staff")).to be_nil
    }
    it("answers nil for a namespace not declared") { expect(fragment.namespace_annotations("Billing")).to be_nil }

    context "when a name cannot be a namespace" do
      it do
        expect { fragment.namespace_annotations("not a name") }
          .to raise_error(CedarPolicy::ParseError, /unexpected token/)
      end

      it do
        expect { fragment.entity_type_annotations("Group", namespace: "not a name") }
          .to raise_error(CedarPolicy::ParseError, /unexpected token/)
      end
    end

    context "when a keyword is unknown" do
      it do
        expect { fragment.entity_type_annotations("Group", in: "Staff") }
          .to raise_error(ArgumentError, /unknown keyword/)
      end
    end
  end

  describe "#to_cedar" do
    it "writes the fragment back as Cedar text that reads the same" do
      written = CedarPolicy::SchemaFragment.new(fragment.to_cedar)
      expect(written.to_cedar).to eq(fragment.to_cedar)
    end

    it { expect(fragment.to_cedar).to include('@doc("Grant credits")', "@audited") }
    it("is also named after Cedar's Rust API") { expect(fragment.to_cedarschema).to eq(fragment.to_cedar) }
  end

  describe "#as_json" do
    it("writes the JSON schema format") { expect(fragment.as_json).to include("Staff", "") }

    it "reads back with .from_json" do
      written = CedarPolicy::SchemaFragment.from_json(fragment.to_json)
      expect(written.to_cedar).to eq(fragment.to_cedar)
    end
  end
end
