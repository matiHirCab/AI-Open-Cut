## 1. Approval

- [ ] 1.1 Matias approves this proposal, spec and design, including the separate catalog decision.

## 2. Bridge adapters (apps/agent-bridge)

- [x] 2.1 Add `src/server/creator.ts` with the 13 tools and register it in `src/server.ts`. Covers all four requirements.
- [x] 2.2 Add `contracts/creator-mcp-tools-v1.json` from the reviewed live definitions.

## 3. Tests

- [x] 3.1 Add `tests/creator-tools.test.ts`: catalog agreement and size, narration plan/preview/commit, failed preview, discard and unknown groups, channel canonical requests, export/import round trip, rejected input, core error passthrough, short planning success and stale source.
- [x] 3.2 Run the unit suite and compare with main. No new failures (existing master-normalization and process-tree failures reproduce on main in the cloud container).

## 4. Docs

- [x] 4.1 Document the tools in `docs/agent-bridge.md`.

## 5. Verification and archive

- [ ] 5.1 Run typecheck, lint, `openspec validate --strict`, and the MCP smoke test on a built bridge.
- [ ] 5.2 After approval, verify the change, archive it into `openspec/specs/creator-mcp-tools`, and rerun validation.
