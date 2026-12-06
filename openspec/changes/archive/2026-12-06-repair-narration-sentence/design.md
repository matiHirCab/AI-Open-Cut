## Context

Main `f7a58396` is project schema 48 with #209 narration manifests: each stored block holds exact display/request/spoken text and a frozen `NarrationBinding` (track, item, asset, start, duration, sourceIn, owned caption/cue refs). Core rejects any edit that breaks a binding unless the block is detached first. Bridge `NarrationBlocksWorkflow` owns preview groups, leases and uncertain-outcome quarantine. `Renderer::render_review_range` renders any in-memory `Project`, so a candidate can be reviewed without persisting. A parallel thread is wrapping `NarrationBlocksWorkflow` as MCP tools in `server/creator.ts`; another thread is shrinking the MCP tool list. This change adds repair on top of both, without editing `narration-blocks/workflow.ts`.

## Goals / Non-Goals

Goals: every #210 acceptance criterion, agent-reachable through MCP, one revision per accept, no silent truncate/stretch, unchanged regions provably identical. Non-goals: see proposal.

## Decisions

### Flow

1. `narration_repair_prepare` (bridge job): read state at `expectedRevision`, locate the block, build the replacement request = persisted block request with `text` replaced (profile attribution and settings untouched), run existing `prepareSpeechSegments` and provider preflight, synthesize via the existing retained-preview path, then call headless `narration_repair_plan` with the generated descriptor (path, duration, origin, probe, alignment). If `preview` is requested, call headless `narration_repair_preview_range`, which builds the same candidate in memory and renders through `render_review_range` into the existing artifact store. Return `{repairId, expectedRevision, plan, acceptable, artifact?}`.
2. `narration_repair_accept`: lease the retained token (same exclusive-lease semantics as #209), call headless `commit_narration_repair` with the plan inputs at `expectedRevision`, consume the token only after acknowledgement.
3. `narration_repair_discard`: release the token, forget the session.

Core recomputes the plan inside commit from authoritative state; the caller's plan is never trusted. The plan returned to the agent is an explanation, and commit fails if the recomputed plan differs from the policy outcome (e.g. new collision) or the revision moved.

### Core module

`crates/editor-core/src/store/narration_repair.rs` with a pure `plan_repair(project, input, generated) -> RepairPlan` and a `build_candidate(project, plan, staged_asset) -> Project` shared by preview and commit, so preview and accept cannot diverge. Commit uses `edit_with_staged_change` and `store_generated_content_tracked` exactly as `commit_narration_blocks` does. Owned captions and cues of the replaced block are removed and regenerated from the new alignment using the existing `SpeechMarkersGenerate` operation and the #209 caption segmentation helper (extracted, not duplicated). Validation reuses `validation/narration_blocks.rs` on the final candidate, extended for the repair record.

### Timing math

`delta = newDuration - oldDuration` (signed, checked). keep_timing: block start fixed; `overflow = max(0, delta)`, `underflow = max(0, -delta)`. With `use_following_gap`, the gap is `nextStart - oldEnd` on the audio track and on the owned caption track (the next non-owned-by-this-block item; end of timeline counts as unbounded). ripple_owned_sequence: moved set = blocks of the same manifest whose binding track equals the replaced block's track and whose start ≥ old end; each moves by `delta` with its caption/cue refs. Collisions are computed against every item on affected tracks not in the moved set, using the existing overlap rules, and against locked flags. All arithmetic is checked u64/i64; negative results are collisions.

### Source text

The replaced block's scalar span `[s, e)` is replaced by the new display text; `manifest.sourceText` is spliced and every later block span shifts by `newScalars - (e - s)`. Display text is stored exactly as given; paragraph ordinal unchanged. Earlier blocks are untouched.

### Persistence

Schema 49 adds `repair: Option<NarrationRepairRecord { timingPolicy, fitAction: Option, previousDisplayText, previousAssetId }>` to `NarrationStoredBlock` (skip when absent so schema-48-shaped blocks serialize identically except for the version). Migration follows the #209 pattern: older schemas forbid the field; current schema validates bounds (previous text ≤ 4096 bytes). The previous asset stays referenced by history, so existing garbage collection keeps it while any generation needs it.

### Preview context

Range = `[max(0, minChanged - before), min(projectEnd, maxChanged + after)]`, `before/after` default 2000, max 10000, resolution defaults to the existing review default. The candidate references the staged WAV through a temporary overlay path under the existing preview artifact root; nothing is written to the project dir.

### Contracts and MCP

New canonical `contracts/narration-repair-v1.json` (valid and invalid prepare/plan/accept cases, fixed independently of live output), headless operations `narration_repair_plan`, `narration_repair_preview_range`, `commit_narration_repair` added to `headless-protocol-v1`, three MCP tools added to `mcp-surface-v1` with the deliberate digest update, ownership index and CODEOWNERS entries. Tools registered in `server/creator.ts` after the creator-exposure PR lands (otherwise a new `server/narration-repair.ts`). Repair workflow lives in `apps/agent-bridge/src/narration-repair/` and reuses the speech application service and #209 lease helpers by import.

### Error semantics

Reuse existing codes only: VALIDATION_FAILED (text, policy, not acceptable), ITEM_NOT_FOUND (manifest/block), REVISION_CONFLICT (stale), TRACK_LOCKED, existing provider errors. No new stable error codes.

## Risks / Trade-offs

- Schema and MCP catalog numbers collide with other in-flight threads; resolved by rebasing whichever lands second.
- Preview of a non-acceptable plan may show overlapping audio; this is deliberate so the problem is audible.
- Process-local sessions are lost on bridge restart; the agent re-prepares (one new inference). Acceptable per #206 ephemeral job semantics (ADR 0005).
- Unowned visuals timed to narration can drift under ripple; documented, shown in preview, and out of scope.
