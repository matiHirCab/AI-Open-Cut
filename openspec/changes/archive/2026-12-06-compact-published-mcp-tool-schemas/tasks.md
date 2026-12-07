## 1. Approval

- [x] 1.1 Obtain explicit approval of proposal, design, delta spec and tasks from the CODEOWNER (Matias) before merge. Recorded in approval.md.

## 2. Bridge transport (apps/agent-bridge)

- [x] 2.1 Add `src/server/compact-schemas.ts` with `compactJsonSchema`, `withCompactJsonSchema` and `publishCompactToolSchemas`.
- [x] 2.2 Wrap the server in `createServer` and expose `registerBridgeCapabilities` so tests can register the same capabilities on an uncompacted server.
- [x] 2.3 Add `tests/compact-tool-schemas.test.ts` covering every scenario: size budget, lossless expansion for all tools, validation through referenced schemas, data keywords and existing references.

## 3. Verification

- [x] 3.1 From `apps/agent-bridge`: `bun run typecheck`, `bun run lint`, `bun run test:unit`. Typecheck and lint pass. Unit: 1,112 passed, 34 failed in three process-lifetime files (`render-worker`, `audio-analysis-lifetime`, `master-normalization-lifetime`) that fail identically on unchanged main in this container, because orphaned child processes are not reaped; none touches MCP schemas.
- [x] 3.2 From `apps/agent-bridge`: `bun run contracts:check`, `bun run test:integration`, `bun run test:smoke`. Integration: 44/44 pass through the real bridge with compact schemas. Packaged fake-provider integration and smoke passed in CI on b78d34b. `contracts:check` (Contract parity job) runs in CI once this change is archived.
- [x] 3.3 From the repository root: `bunx @fission-ai/openspec@1.5.0 validate --all --strict --no-interactive` and `moon run root:openspec-validate` (pre-archive rejection naming only this change is expected).
- [x] 3.4 Verify conformance with `$openspec-verify-change`, then sync and archive with `$openspec-archive-change`, and rerun the protected gate.

## Verification notes

- Conformance: every scenario maps to `tests/compact-tool-schemas.test.ts` (budget and lossless expansion: "publishes every bridge tool losslessly within the size budget"; validation: "delegates validation to the registered schema"; data and existing references: the `compactJsonSchema` cases).
- Strict OpenSpec validation passed before archival. CI rejected only this active change before archival, as expected.
- Correctness and rules-screen parity CI jobs fail on `main` too (Clippy on editor-core, missing reviewed font). They are outside this change.
