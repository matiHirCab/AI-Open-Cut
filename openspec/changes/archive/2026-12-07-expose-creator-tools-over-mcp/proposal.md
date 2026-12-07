## Why

Three merged creator features are unreachable by an agent. Narration blocks (#209), channel style packs (#211) and short-candidate planning (#218) run only as source JSON-lines CLIs (`narration-blocks-cli.ts`, `channel-packs-cli.ts`, `short-candidates-cli.ts`). An MCP client such as Codex or Claude cannot call them, and the packaged bridge does not ship them. The December 2026 repository review ranked this as item 6: merged work that the agent cannot use.

## What Changes

- Add 13 uniquely named MCP tools that wrap the existing application services without new domain logic:
  - Narration blocks: `narration_blocks_plan`, `narration_blocks_preview` (a process-local `tts` job), `narration_blocks_preview_result`, `narration_blocks_commit`, `narration_blocks_reconcile`, `narration_blocks_discard`.
  - Channel style packs: `channel_pack_list`, `channel_pack_get` (with an `asPackageJson` export option), `channel_pack_capture`, `channel_pack_update`, `channel_pack_import`, `channel_pack_apply`.
  - Short planning: `short_candidates_plan`.
- Keep the schemas small. The 13 tools add about 50 KB of schema before the separate wire compaction. Channel pack packages are declared as opaque objects in output schemas and are still validated by the existing `channelPackSchema` parser before they are returned.
- Add a separate canonical catalog, `contracts/creator-mcp-tools-v1.json`, for the 13 definitions, and a test that keeps live registrations, that catalog, and disjointness from `mcp-surface-v1.json` in agreement.
- Document the tools in `docs/agent-bridge.md`.

The source CLIs stay as they are.

## Capabilities

### New Capabilities

- `creator-mcp-tools`: the creator workflows above, reachable over MCP with the same semantics as their CLIs.

### Modified Capabilities

None. `narration-blocks`, `channel-style-packs` and `source-grounded-short-planning` keep their requirements. Their statements that existing MCP registrations stay unchanged remain true: no existing tool changes.

## Compatibility

Additive. New, uniquely named tools only. No existing tool, schema, error code, headless operation, provider protocol or persisted project shape changes. `mcp-surface-v1.json` is untouched. Errors reuse the canonical catalog. Short-planning failures map to it as: input and limit to `INVALID_ARGUMENT`, source to `VALIDATION_FAILED`, stale to `REVISION_CONFLICT`, internal to `INTERNAL_ERROR`, and core errors keep their code.

## Non-goals

- Changing `mcp-surface-v1.json` or its predecessor pins (see design.md).
- Durable production requests (still behind their opt-in flag).
- #210 sentence repair and #219 short assembly. #210 will add its tools next to these after this change lands.
- Shrinking the existing tool list; that is a separate change.
- Real Kokoro synthesis in CI. Narration tools are tested with the existing deterministic test provider.

## Impact

New `apps/agent-bridge/src/server/creator.ts`, one registration line in `src/server.ts`, the new catalog, a new unit test file, and docs. No Rust, Python, headless or persisted changes.
