# Reveal and comparison scenes

## Purpose

Provide bounded, original, editable reveal, current-versus-redesigned comparison and verdict/CTA scene recipes in landscape and short layouts, discoverable through a read-only MCP resource and reusable across videos through channel packs.

## Requirements

### Requirement: Discoverable versioned read-only scene recipes
The bridge SHALL serve deterministic `native-reveal-comparison-v1` JSON, identical to the canonical fixture, through a read-only MCP resource at `opencut://recipes/native-reveal-comparison-v1`, and the existing `create_motion_graphics` prompt SHALL name that resource in one added sentence while keeping its name, arguments, single-message shape and all prior guidance and recipe JSON. The data SHALL contain exactly three recipes, `reveal`, `comparison` and `verdict`, each with a `landscape` (1920x1080) and a `short` (1080x1920) variant at 30 fps and 3000 ms, built only from ordinary native shape, text, media and component records with original synthetic provenance. Retrieval MUST NOT edit projects, import assets, render or call providers. No MCP tool, headless operation, error code, project field or schema version SHALL be added or changed.

#### Scenario: R1 discover and retrieve from source and package
- **WHEN** source and freshly packaged MCP clients list resources, read the recipe resource and retrieve the prompt
- **THEN** the resource bytes equal the canonical fixture, the prompt names the resource, earlier hero, motif and role/team readers still parse, the tool list is unchanged and no project or provider side effect occurs

### Requirement: Editable slot surface with independent instances
Each recipe variant SHALL create one component definition whose slots use only existing typed properties (`text.document`, `text.color`, `media.asset`, `shape.fill.color`, `visual.hidden`) with the ids, defaults and length bounds documented in the fixture. Two instances of one definition MUST resolve their own slot values and defaults independently; clearing an instance's overrides MUST restore definition defaults without changing the other instance or shared geometry.

#### Scenario: R2 customize two instances independently
- **WHEN** two instances of each recipe receive different text, artwork and palette values, and one later clears its overrides
- **THEN** each instance renders its own values, the other instance and the shared definition are unchanged, and the cleared instance renders the defaults

### Requirement: Comparison sides keep labels and provenance
The comparison recipe SHALL have two fixed sides with stable ids `current` and `redesigned`, each owning its own label, artwork and accent slots, placed left/right in landscape and top/bottom in short. A swap or replacement MUST be an explicit slot update; the core MUST NOT infer or exchange pairings. After any update, each side's rendered label and its `media.asset` value in project state MUST match what that side was last given.

#### Scenario: R3 swap and replace without cross-wiring
- **WHEN** an instance swaps its two artwork slot values, then replaces only `redesigned_artwork`
- **THEN** project state shows each side's asset id exactly as submitted, `current` still renders the current label and its asset, and no other side or instance changes

### Requirement: Long text, transparent artwork and missing inputs
Every text leaf SHALL use existing text layout with bounds inside the documented safe area, word wrap and shrink fit, so text up to the slot maximum is fully shown and text that cannot fit at size 1 keeps all content and reports overflow rather than being truncated or clipped. Artwork leaves SHALL be center-anchored at scale 1 inside frames of at least 560x560 with no crop or mask, so managed images within the frame dimensions are fully visible and centered and their transparent pixels show the frame paint. Required slots with missing values, unknown asset ids or non-image assets, and text outside slot bounds, MUST fail with the existing typed errors and leave project, history and resources unchanged.

#### Scenario: R4 render maximum-length text
- **WHEN** every text slot receives its maximum length of wide characters in both variants
- **THEN** all glyph ink lies inside the safe area, no characters are dropped from the evaluated layout, and the selected font size is not larger than authored

#### Scenario: R5 render transparent and small artwork
- **WHEN** a 512x512 image with transparent regions and a 64x64 image are bound to artwork slots
- **THEN** each image's full extent is centered in its frame, transparent pixels show the frame color and nothing outside the frame changes

#### Scenario: R6 reject missing or invalid inputs atomically
- **WHEN** a batch builds a scene but a required artwork is absent, an asset id is unknown or refers to audio, or a label exceeds its bound
- **THEN** the existing canonical error is returned and no definition, instance, revision, history entry or artifact is published

### Requirement: Canonical transactional lifecycle
Each recipe variant's documented build MUST be one `timeline_batch_edit` at the current revision and one undo step. Stale revisions MUST return retryable REVISION_CONFLICT; locked tracks MUST return TRACK_LOCKED; both preserve complete prior state. Undo, redo and reopen MUST restore definitions, instance values and stored animation exactly.

#### Scenario: R7 stale revision, lock and history
- **WHEN** a build or customization uses a stale revision or targets a locked track, and a successful build is undone, redone and reopened
- **THEN** failures leave state unchanged with the existing codes, and history operations restore exact definitions, instance values and channels

### Requirement: Reuse across two videos and native evidence
The scenes SHALL be reusable in a second project through existing channel-pack capture and apply with explicit image bindings, after which both projects MUST be edited independently. Source and packaged native verification SHALL render a frame and a short range of every recipe in both variants and in both projects, and MUST check independently authored expectations (artwork center and extent, side labels and accents, palette, safe-area text bounds, reveal opacity states) within existing PNG and encoded tolerances, including frame/range parity. Blank, wrong-side or wrong-size output MUST fail verification. Rendering MUST NOT change project state. Desktop slot editing evidence SHALL be reported separately and MUST NOT be claimed from cloud runs.

#### Scenario: R8 reuse in a second project
- **WHEN** project A's three landscape scenes are captured into a channel pack and applied to project B with explicit artwork bindings, then each project customizes its comparison labels differently
- **THEN** both projects render their own labels and artwork, and editing one project never changes the other or the saved pack

#### Scenario: R9 reject false native evidence
- **WHEN** verification receives blank frames, swapped side labels, wrong dimensions or a missing reveal state
- **THEN** it fails instead of deriving expectations from production output

