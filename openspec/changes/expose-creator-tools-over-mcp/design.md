## Context

The narration, channel pack and short planning features each have a tested application service and a source CLI. The MCP server already has the pieces the tools need: a shared headless client, a shared speech service and a process-local job registry.

## Decisions

### Thin adapters over the existing services
`src/server/creator.ts` calls `NarrationBlocksWorkflow`, the channel request/result schemas and `ShortCandidatePlanner` exactly as the CLIs do. No domain validation is added in the bridge. This keeps ADR 0003 boundaries: the bridge orchestrates, editor-core validates.

### Narration preview is a job; its result is read by a separate tool
Speech for up to 32 blocks can take minutes, longer than many MCP clients wait for one call. Preview therefore runs as a `tts` job. The existing job schema cannot carry a narration group without changing a shared public schema used by many tools, so the group outcome is kept in a small bridge-side map and read with `narration_blocks_preview_result`. Alternative considered: add a `narrationPreview` field and job kind to `jobSchema`. Rejected because it changes the output schema of every job-returning tool and collides with the parallel tool-list shrink work.

Commit, reconcile and discard run inline. Commit is one core transaction that the workflow already marks non-cancellable.

### Process-wide narration state
HTTP transport may create one `McpServer` per request. The workflow and preview results are keyed by the process's speech service in a `WeakMap`, so a group made in one request is visible to the next. The workflow is never closed from the server: `speech.close()` at bridge shutdown already disposes retained narration previews, and `workflow.close()` would close the shared speech service's narration path for every session.

The workflow allows one command at a time. While a preview job runs, other narration calls fail with a clear "already processing" error rather than queueing.

### Separate canonical catalog
`docs/spec-driven-development.md` names `mcp-surface-v1.json` as the MCP catalog. About 30 existing tests pin that file's raw bytes and digests through chains of predecessor projections, and adding tools to it would require a new projection threaded through each of them. This change instead adds `contracts/creator-mcp-tools-v1.json` with the same `toolDefinitions` shape and a test that checks live registration against it and disjointness from the base surface. Alternative considered: extend `mcp-surface-v1.json` and add a `removeCreatorMcpAdditions` projection to every pinned test. Rejected for size and conflict risk; it can be folded in later if the catalogs are consolidated. The new catalog is not yet listed in `contract-ownership-v1.json`, because that file is also raw-pinned; the reviewer should confirm this is acceptable.

### Compact schemas
Channel pack outputs declare `package` as an opaque object instead of inlining the 318 KB native component schema. Responses are still parsed with `channelPackSchema`. Input schemas reuse the existing ones, which are small (largest: channel apply, about 8 KB).

## Risks

- Narration preview results are process-local and lost on restart, like all jobs here. The source text and plan are kept by the agent, so a lost group is re-previewed.
- Real Kokoro synthesis is not exercised in CI; tests use the deterministic narration test provider.

## Rollback

Remove the registration line in `server.ts`. Nothing is persisted by the adapters.
