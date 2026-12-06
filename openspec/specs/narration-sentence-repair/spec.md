# narration-sentence-repair Specification

## Purpose
Reviewed re-voicing of one owned narration sentence: pinned-request synthesis, an explicit keep-timing or ripple impact plan, an uncommitted range preview and one atomic accept with a persisted repair record.
## Requirements
### Requirement: Bounded single-block repair preparation
The bridge SHALL prepare a repair for exactly one live narration block identified by project, manifest and block ID at an expected revision. The replacement display text MUST be nonblank after the pinned narration trim set, fit 4096 UTF-8 bytes and min(4096, provider maxTextCharacters) Unicode scalars before and after spoken-text resolution, and MUST be resolved with the block's persisted effective request and profile snapshot without consulting the profile library. Voice, language, speed and text options MUST stay identical to the block's pinned request. Synthesis SHALL use the existing provider preflight and retained-preview path; a missing block, detached block, stale revision at preparation, blank or oversized text, unsupported provider capability, provider failure or cancellation SHALL fail with existing typed errors and SHALL NOT mutate the project.

#### Scenario: Prepare a replacement with the pinned profile
- **WHEN** a caller prepares new wording for a live block after the shared profile it was planned with has been edited or deleted
- **THEN** the replacement request equals the block's persisted request except for its text, spoken segments come from existing text preparation, and the project revision is unchanged

#### Scenario: Reject invalid replacement input
- **WHEN** the block is missing or detached, the text is blank or exceeds byte, scalar or provider limits, or the provider rejects the voice or language
- **THEN** preparation fails before inference where the limit is known in advance, and no preview token, project, history or asset change remains

#### Scenario: Cancel or fail synthesis
- **WHEN** synthesis fails or the prepare job is cancelled before a plan is produced
- **THEN** no repair session is published and any owned temporary output is cleaned through the existing preview lifecycle

### Requirement: Explicit timing policy and impact plan
Core SHALL compute a deterministic impact plan from the actual generated duration and the selected policy, `keep_timing` or `ripple_owned_sequence`. The plan MUST list the replaced block's old and new audio interval, every moved block with old and new start, every owned caption and cue that is removed, created or moved, the source-text span change, `overflowMs`, `underflowMs`, and every collision. With `keep_timing`, the block keeps its start; a shorter result is reported as underflow; a longer result is overflow and is acceptable only when the caller selected the fit action `use_following_gap` and the free interval after the block on its audio track and on the owned caption track is at least the overflow. With `ripple_owned_sequence`, only later blocks of the same manifest bound to the same audio track, and their owned captions and cues, shift by the signed duration delta. Items on other tracks, unowned items, other manifests and unrelated markers MUST NOT move. Overlap with any non-moving item, a negative resulting time, a locked affected track or any binding that cannot be rebound SHALL be reported as a collision. A plan with unresolved overflow or any collision MUST NOT be acceptable. No audio SHALL be truncated, time-stretched or resynthesized at a different speed to fit.

#### Scenario: Shorter, equal and longer replacements under keep-timing
- **WHEN** the replacement is shorter than, equal to, or longer than the original block audio with keep_timing and no fit action
- **THEN** shorter reports underflow and is acceptable, equal reports zero overflow and underflow, and longer reports exact overflow and is not acceptable

#### Scenario: Fit overflow into a following gap
- **WHEN** a longer replacement selects use_following_gap and the free space after the block is at least the overflow on every owned track, and in a second case is smaller than the overflow
- **THEN** the first plan is acceptable with no other item moved, and the second reports the blocking item as a collision and is not acceptable

#### Scenario: Ripple only the owned sequence
- **WHEN** a replacement changes duration under ripple_owned_sequence in a project that also has video, music, unowned captions and a second manifest
- **THEN** only later blocks of the same manifest and their owned captions and cues move by the exact delta, and every other item and marker is byte-identical in the plan's candidate

#### Scenario: Report ripple collisions and locks
- **WHEN** a rippled owned interval would overlap a non-moving item, move before zero, or touch a locked audio or caption track
- **THEN** the plan lists each collision with the item and track involved and is not acceptable

### Requirement: Uncommitted affected-range preview
The workflow SHALL render a review of the affected range, from the earliest changed time minus bounded context to the latest changed time plus bounded context and clipped to the project, from an in-memory candidate project built by the same code path as accept. Context SHALL default to 2000 ms each side and MUST NOT exceed 10000 ms. Rendering MUST use the existing review renderer and artifact delivery, and MUST NOT write the project, history, drafts or managed assets. The preview MUST be produced even for a plan that is not acceptable, so the overflow or collision can be reviewed.

#### Scenario: Review without committing
- **WHEN** a caller prepares a repair with preview enabled
- **THEN** the returned review artifact contains the replacement audio and surrounding context, and the project revision, history, drafts and asset store are unchanged

### Requirement: Atomic accept, discard and stale replan
Accepting an acceptable plan SHALL publish, in one core transaction at the plan's expected revision, the imported replacement asset, the rebound block (new display text, request text, spoken segments, binding, owned caption/cue references), the moved owned items, regenerated owned cues and captions, and the manifest source text with the replaced span and all later block spans adjusted. The result MUST be one revision and one undo step. The previous asset SHALL remain retained by history through existing ownership. Captions for the block SHALL be regenerated only if the manifest has a caption selection, and only from actual alignment carrying a model identity; otherwise accept fails before import. If the project revision changed, accept SHALL fail with REVISION_CONFLICT and a new plan MUST be prepared against the current revision, reusing the retained synthesis without new inference while it is retained. Locked tracks, missing references, invalid durations, late validation or persistence failure before the commit point SHALL roll back completely. Discard SHALL release the retained synthesis and change nothing. An uncertain acknowledgement SHALL quarantine the session against reuse and support read-only reconciliation that only acknowledges an exactly matching committed block.

#### Scenario: Accept as one undo step
- **WHEN** an acceptable plan is accepted at its revision and then undone and redone
- **THEN** one revision contains the whole repair, undo restores the original block, audio, owned captions, cues and source text exactly, and redo restores the repair exactly

#### Scenario: Discard preserves state
- **WHEN** a prepared repair is discarded
- **THEN** the project, history and assets are byte-identical to before preparation and the session can no longer be accepted

#### Scenario: Stale revision requires replan
- **WHEN** the project changes after preparation and the caller accepts the old plan
- **THEN** accept fails with REVISION_CONFLICT without mutation, and a replan at the new revision reuses the retained audio without inference

#### Scenario: Roll back late failures
- **WHEN** an affected track becomes locked, a reference is missing, a duration is invalid, caption alignment is unavailable, or persistence fails before the commit point
- **THEN** no asset, item, manifest, history or alias change remains

### Requirement: Unchanged regions stay identical
Accept MUST leave every block other than the replaced one byte-identical except for moved timing and adjusted source spans under ripple, and MUST leave every asset, item, marker and track outside the impact plan byte-identical. The block ID, manifest ID and native item ID of the replaced block SHALL be preserved; the asset ID changes to the new asset.

#### Scenario: Independent unchanged-region assertions
- **WHEN** any accepted repair is compared with the pre-repair project
- **THEN** a structural diff contains only the entries listed in the impact plan

### Requirement: Persisted repair record
Each block repaired by this workflow SHALL record its timing policy, selected fit action, previous display text and previous asset ID in an optional bounded `repair` record. The record MUST survive undo, redo and reopen without the profile library or provider, and MUST be validated against the block's current binding.

#### Scenario: Reopen keeps the chosen policy
- **WHEN** a repaired project is closed, reopened, undone and redone
- **THEN** the block's text, audio binding and repair record (policy, fit action, previous text, previous asset) match each committed generation exactly

