## ADDED Requirements

### Requirement: Compact lossless published tool schemas
The bridge SHALL publish each tool's input and output JSON Schema with every repeated schema subtree of meaningful size stored once under that schema's root `$defs` and referenced by a local `$ref`. Expanding the references MUST reproduce exactly the schema derived from the registered Zod definition, so tool names, annotations, structural schemas, the canonical MCP catalog and protocol version remain unchanged. Data keywords such as `const`, `default` and `enum` MUST NOT be rewritten, and schemas that already use references MUST be published unchanged. Tool input and output validation MUST continue to use the registered schemas. The complete `tools/list` result MUST stay within 1,500,000 bytes and each tool's published input plus output schema within 160,000 bytes.

#### Scenario: List tools within the size budget
- **WHEN** an MCP client lists the bridge's tools
- **THEN** the complete result is at most 1,500,000 bytes and no tool's published schemas exceed 160,000 bytes

#### Scenario: Expand published schemas losslessly
- **WHEN** every local `$ref` in a published tool schema is replaced by its `$defs` entry
- **THEN** the result equals the schema published for the same registered definition without compaction, for every registered tool

#### Scenario: Validate calls with the registered schemas
- **WHEN** a client calls a tool whose published schema uses `$ref`
- **THEN** valid input is accepted, its structured output is returned, and input that violates a referenced subschema is rejected

#### Scenario: Leave data and existing references untouched
- **WHEN** a schema contains repeated `const` or `default` values, or already contains `$ref` or `$defs`
- **THEN** those values are not replaced and an already-referencing schema is published unchanged
