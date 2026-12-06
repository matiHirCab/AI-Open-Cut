## Why

#210 (roadmap #206, workstream SE2) lets a creator correct one narrated sentence while keeping the rest of the edit intact, and review the local result before accepting it. #209 (merged) made every published sentence an independently identified narration block with frozen native bindings, but explicitly forbids duration-changing repair: today the only route is to detach the block and regenerate or replace it by hand, losing ownership and leaving the agent to work out timing on its own. No agent-reachable workflow exists for this.

## What Changes

- Add a reviewed **sentence repair** for one live narration block: the caller supplies new display wording for the selected block; the bridge resolves it with the block's own pinned profile snapshot (no library relookup), synthesizes it through the existing retained-preview path, and core computes an **impact plan** against the expected revision.
- Two explicit timing policies, chosen by the caller:
  - `keep_timing`: the block keeps its start. A shorter result leaves reported silence (`underflowMs`). A longer result reports `overflowMs` and cannot be accepted unless the caller selected the supported fit action `use_following_gap` and the free space after the block on every owned track is large enough. Nothing is ever truncated, time-stretched or sped up silently.
  - `ripple_owned_sequence`: later blocks of the same manifest on the same audio track, together with their owned captions and cues, shift by the duration delta. Unrelated items, tracks and other manifests never move; any resulting overlap, negative time or locked track is listed as a collision and blocks acceptance.
- **Preview without commit**: core renders the affected range (changed span plus bounded surrounding context) from an in-memory candidate project using the existing review renderer. No project, history, draft or managed-asset state changes until accept.
- **Accept** publishes the replacement audio, rebound block, moved owned captions/cues and an updated manifest source text in one core transaction at the plan's revision: one revision and one undo step. **Discard** releases the retained preview with no project change. A stale revision requires a fresh plan (reusing the retained synthesis, no new inference).
- Persist the chosen replacement and timing policy on the block (`repair` record) so undo/redo/reopen restore them exactly. Project schema 48 → 49 with deterministic migration (empty repair records).
- **Agent reachability**: three MCP tools `narration_repair_prepare` (job: synthesize, plan, optional preview render), `narration_repair_accept`, `narration_repair_discard`, plus matching headless operations, a canonical `narration-repair-v1` fixture and governed consumers. Listing blocks to choose a target comes from the separate "expose creator features" work (narration block MCP wrappers); this change does not duplicate it.

## Capabilities

### New Capabilities
- `narration-sentence-repair`: prepare/preview/accept/discard of one block replacement with explicit timing policy, impact plan, collision and overflow reporting, and agent-visible tools.

### Modified Capabilities
- `narration-blocks`: lift the "no duration-changing sentence repair" exclusion only for the dedicated repair transaction; every other invalidating legacy edit still fails.
- `project-persistence`: schema 49 adoption of optional per-block repair records across current state and retained history.
- `agent-bridge`: MCP exposure of the repair workflow.

## Impact

editor-core model/validation/store (new repair module), headless dispatch, bridge repair workflow + MCP registrations, canonical contracts (`narration-repair-v1`, headless-protocol, mcp-surface catalog digest, ownership index), docs (`docs/narration-blocks.md`), scenario tests. No new provider, model download, paid API, renderer or desktop UI.

Additive public operations and MCP tools. Schema 49 is a deliberate persisted transition: older binaries reject it rather than drop repair records. Other in-flight threads may also bump the schema or MCP catalog; whichever merges second rebases and renumbers, and this change claims no specific number beyond "next after main".

## Non-goals

Automatic retiming of all tracks, a general NLE ripple tool, moving unowned visuals that happen to line up with narration, full-video regeneration, multi-block repair in one transaction, resegmenting the manifest, changing the pinned profile/voice/speed of the block, time-stretching or speeding audio to fit, #208 audition/pronunciation risk, installed desktop controls, durable (restart-surviving) repair sessions. #208 WIP on Matias's machine is not touched.

## Baseline and authorization

GitHub main `f7a58396` (schema 48, includes #229). #209 merged via #232; #210 open. Per AGENTS.md this change needs explicit approval of proposal, design, delta specs and tasks before any executable edit. No merge or deployment is implied.
