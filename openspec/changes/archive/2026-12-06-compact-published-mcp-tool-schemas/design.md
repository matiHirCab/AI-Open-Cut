## Context

The MCP SDK (`@modelcontextprotocol/server` 2.0.0) converts each registered Standard Schema to JSON Schema by calling `schema["~standard"].jsonSchema.input|output({ target: "draft-2020-12" })` on every `tools/list`. Zod inlines every reused subschema, so the edit-operation union (about 760 KB inlined) and project state (about 660 KB inlined) are repeated in full across tools and within each tool. The repository's own contract test already notes that AJV runs out of memory compiling the expanded draft output schema.

## Decisions

### Compact at the published-schema boundary, keep Zod as the source of truth

`publishCompactToolSchemas(server)` wraps `McpServer.registerTool` once, before any tool is registered. Each Zod input/output schema is wrapped in a Standard Schema object that delegates `validate`, `types`, `vendor` and `version` to the original and replaces only `jsonSchema.input/output` with a cached, compacted conversion. Registrars, Zod schemas and handlers are untouched, so the ownership boundaries in AGENTS.md hold (bridge transport only) and the catalog parity harness, which reads the Zod schemas directly, keeps comparing the same definitions.

Alternatives considered:
- Zod `reused: "ref"`: the SDK does not pass conversion options through `~standard.jsonSchema`, and Zod's generated names are long and unstable across schema edits.
- Replacing the low-level `tools/list` handler: requires private SDK state (`_registeredTools`) and duplicates SDK logic.
- Loosening or dropping output schemas: larger saving, but changes the published contract and conflicts with the `Complete bounded MCP conformance validation` requirement. Left out of scope.

### Compaction algorithm

1. Return the schema unchanged if it already contains `$ref`, `$defs`, `$dynamicRef`, `$anchor` or `$id`, so existing resolution is never altered.
2. Walk only schema positions defined by JSON Schema 2020-12 (`properties`, `patternProperties`, `dependentSchemas`, `items`, `prefixItems`, `additionalProperties`, `allOf`/`anyOf`/`oneOf`, `not`, `if`/`then`/`else`, `contains`, `propertyNames`, `unevaluated*`, `contentSchema`). Data keywords such as `const`, `default`, `enum` and `examples` are never touched. The root is never replaced.
3. Count each subtree by its exact JSON serialization, descending only into the first copy so nested repeats are not over-counted.
4. Replace every subtree that occurs at least twice and serializes to at least 48 bytes with `{"$ref":"#/$defs/sN"}`, where `N` is assigned in deterministic traversal order. Definitions are themselves compacted.

The output is deterministic for a given input. Expanding every reference yields the original schema exactly, which the test checks for all registered tools.

## Risks

- A client that cannot resolve local `$ref` would see less detail. `$defs`/`$ref` are core JSON Schema 2020-12, which every published schema already declares via `$schema`, and both validators shipped with the MCP SDK resolve them. Mitigation if a real client fails: revert the one-line wrap in `server.ts`.
- Root `$defs` sits next to `$schema` and `type: "object"`, which the SDK still adds for input roots. Verified with the SDK's own client.

## Security and privacy

No new inputs, files, network access or logged data. Validation behavior is unchanged.

## Rollback

Remove the `publishCompactToolSchemas` wrap in `createServer`. No persisted data or contract artifacts change.
