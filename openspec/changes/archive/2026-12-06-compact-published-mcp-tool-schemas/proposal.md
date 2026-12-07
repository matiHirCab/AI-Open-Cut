## Why

An MCP client loads the whole `tools/list` result before it can use the bridge. That result is 8,810,062 bytes for 97 tools, roughly 2 million tokens, so clients and models most likely cannot load the server at all. Nearly all of the size is repetition: the SDK inlines the full project-state schema and the full edit-operation union into every tool that uses them, and repeats shared subschemas inside each one.

## What Changes

- The bridge publishes each tool's input and output JSON Schema in a compact form. Any schema subtree that occurs more than once in that tool's schema is stored once under the schema's root `$defs` and referenced with a local `$ref`.
- Expanding those references reproduces the previously published schema exactly. Validation still runs on the registered Zod schemas, so accepted and rejected inputs and outputs do not change.
- The published schema is computed once per tool instead of on every `tools/list` request.
- A test enforces a byte budget for `tools/list` (1,500,000 bytes total, 160,000 bytes of schema per tool) and proves the compact form expands to the uncompacted schema for every registered tool.

Measured result: `tools/list` drops from 8,810,062 to 1,233,458 bytes (86% smaller).

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `agent-bridge`: adds a requirement for compact, lossless published tool schemas with a size budget.

## Impact

- Code: `apps/agent-bridge/src/server/compact-schemas.ts` (new), `apps/agent-bridge/src/server.ts` (wraps the server and exposes `registerBridgeCapabilities`), one new test file.
- Compatibility surfaces: the client-visible structure of every tool schema is unchanged after `$ref` expansion. The canonical MCP catalog (`contracts/mcp-surface-v1.json`), its digest, tool names, annotations, prompts, resources, capability identifiers and protocol version do not change. Clients must resolve local `$ref`/`$defs`, which is standard JSON Schema 2020-12 (the dialect the schemas already declare) and is supported by the SDK's AJV and CfWorker validators. Not a breaking change.
- No editor-core, headless, persisted-project, provider or migration changes.

## Non-goals

- Changing, loosening or dropping any tool's input or output schema. Further cuts (for example slimmer state-returning output schemas, or opt-in toolsets with fewer default tools) change the public MCP contract and need their own approved change.
- Sharing definitions across different tools. MCP publishes each tool schema standalone.
- Changing the canonical catalog's storage or its parity harness.
