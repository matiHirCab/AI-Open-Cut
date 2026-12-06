## 1. Approval

- [ ] 1.1 Obtain explicit approval of proposal, design, delta spec and tasks from the CODEOWNER (Matias) before merge. The implementation is published in a draft pull request for that review.

## 2. Bridge transport (apps/agent-bridge)

- [x] 2.1 Add `src/server/compact-schemas.ts` with `compactJsonSchema`, `withCompactJsonSchema` and `publishCompactToolSchemas`.
- [x] 2.2 Wrap the server in `createServer` and expose `registerBridgeCapabilities` so tests can register the same capabilities on an uncompacted server.
- [x] 2.3 Add `tests/compact-tool-schemas.test.ts` covering every scenario: size budget, lossless expansion for all tools, validation through referenced schemas, data keywords and existing references.

## 3. Verification

- [x] 3.1 From `apps/agent-bridge`: `bun run typecheck`, `bun run lint`, `bun run test:unit`. Typecheck and lint pass. Unit: 1,112 passed, 34 failed in three process-lifetime files (`render-worker`, `audio-analysis-lifetime`, `master-normalization-lifetime`) that fail identically on unchanged main in this container, because orphaned child processes are not reaped; none touches MCP schemas.
- [ ] 3.2 From `apps/agent-bridge`: `bun run contracts:check`, `bun run test:integration`, `bun run test:smoke`. Integration: 44/44 pass through the real bridge with compact schemas. `contracts:check` and packaged smoke still to run (CI).
- [ ] 3.3 From the repository root: `bunx @fission-ai/openspec@1.5.0 validate --all --strict --no-interactive` and `moon run root:openspec-validate` (pre-archive rejection naming only this change is expected).
- [ ] 3.4 Verify conformance with `$openspec-verify-change`, then sync and archive with `$openspec-archive-change`, and rerun the protected gate.
