## Context

#212 depends on #211 (channel style packs, merged in PR #231). Existing foundations: the native hero card, motif pack and role/team examples (read-only recipe JSON served through the `create_motion_graphics` prompt), typed component slots including solid color slots, opt-in text layout with `fit`, instance slot editing in the desktop, and channel-pack capture/apply. Media items render at intrinsic size times `transform2d` scale with a normalized anchor; there is no image fit mode. The project schema is 47 on main (48 in open PR #229). A parallel thread is shrinking MCP tool schemas, so this change must not add tools.

## Goals / Non-Goals

**Goals:** three original editable scene recipes with landscape and short variants; explicit slot surface; comparison sides that never cross-wire; long text and transparent artwork without clipping or silent truncation; agent discovery without tool-list growth; reuse across two projects through channel packs; independent lifecycle and native pixel evidence.

**Non-Goals:** see proposal. No renderer, schema, headless operation, tool, error code or provider change.

## Decisions

### D1. Read-only ordinary recipe data, same shape as native-role-team-v1

The canonical fixture `contracts/native-reveal-comparison-v1.json` holds, per recipe and variant, one `component_create` (with `resultAlias`), one `component_define_slots` referencing that alias, and example `add_component_instance` operations, all submitted in one `timeline_batch_edit` at the current revision. Placeholders are limited to literal `$overlay` and `$artwork_*` values that the agent replaces with an existing root overlay track id and existing managed image asset ids. This reuses the proven role/team pattern and existing core validation, aliases, revisions and history.

Alternative: a server-side factory tool that builds the scenes. Rejected: it would add a tool schema, duplicate core validation in the bridge and conflict with the tool-shrinking work.

### D2. Recipe geometry, slots and limits

Durations are 3000 ms at 30 fps. Safe areas: landscape content inside x 96..1824, y 54..1026; short content inside x 60..1020, y 220..1540 (top and bottom reserved for platform UI). All text and artwork stays inside these.

- `reveal`: background, accent glow (ordinary ellipse), artwork frame, centered artwork, `title` and `subtitle` text. Slots: `title` (1..60 scalars, required), `subtitle` (1..120, with `subtitle_hidden` boolean), `artwork` (managed image, required), `background_color`, `accent_color`, `frame_color`, `title_color`. Motion: one existing `transform.opacity` channel on the scene instance (0 to 1 over 400 ms), stored as ordinary editable keyframes.
- `comparison`: background, heading, divider, two sides with fixed ids `current` (left in landscape, top in short) and `redesigned` (right or bottom). Each side has panel, accent bar, artwork frame, centered artwork and label text. Slots: `current_label` (default `CURRENT`, 1..24), `current_artwork`, `current_accent`, `redesigned_label` (default `REDESIGNED`, 1..24), `redesigned_artwork`, `redesigned_accent`, `background_color`, `divider_color`, `heading` (1..60, `heading_hidden`). Labels and artwork live in separate slots, so swapping sides is an explicit update of both artwork slots (and labels if wanted); nothing infers pairing. The example instance binds `$artwork` to `current` and `$artwork_alt` to `redesigned`.
- `verdict`: background, verdict panel, artwork frame, centered artwork, `verdict` text (1..120) and `cta` text (1..40) whose fixed rounded text background forms the CTA pill. Slots: `verdict`, `cta`, `cta_hidden`, `artwork`, `background_color`, `panel_color`, `frame_color`, `text_color`, `cta_color`.

Caps per variant: at most 16 visual leaves and at most one animation channel. The six definitions together stay well inside channel-pack v1 limits (16 recipes, 1024 items, 32 image dependencies).

### D3. Artwork without cropping (open decision)

Baseline (recommended for this slice, no schema change): every artwork frame is at least 560x560 (reveal 720x720 in both variants, comparison 640x640 landscape and 560x560 short, verdict 560x560). The artwork leaf uses anchor (0.5, 0.5) positioned at the frame center at scale 1, so a managed image whose pixel dimensions are within the frame is fully visible and centered; transparent pixels show the frame paint. No mask or crop is applied, so content is never cut. Guidance requires the agent to read the asset's probe width/height from project state and to prepare oversized artwork first (for example with #220 preparation, bounded at 512x512). Smaller artwork is not upscaled.

Alternative (core fit): add an opt-in `fit: contain` box to image media in editor-core so any size is scaled into the frame. This is the robust answer but needs a project schema bump, a migration, renderer changes, channel-pack component schema work, and it would collide with PR #229's schema 48. It is out of scope for this change and would be its own approved OpenSpec change if chosen.

### D4. Long text and missing inputs

Every text leaf has `layout.bounds` (width and height inside the safe area), `wrap: word`, `fit: shrink` and center alignment. Existing core layout shrinks to the largest fitting integer size and, when even size 1 overflows, keeps the whole content and reports overflow; nothing is truncated or clipped. Slot `maxLength` constraints bound input. Required slots without a valid value, unknown asset ids, non-image assets and stale revisions fail with the existing typed errors and atomic rollback. Optional text is hidden with its `*_hidden` slot rather than an empty string. `component_instance_update` replaces the whole slot map, so guidance tells agents to resend overrides they keep.

### D5. Agent reach: one MCP resource and one prompt pointer

Register static resource (compact JSON body) `native-reveal-comparison-v1` at `opencut://recipes/native-reveal-comparison-v1` (application/json) returning the canonical fixture bytes. Append one sentence to `create_motion_graphics` naming the resource and when to use it. Resource description stays one short sentence. This adds zero tool schemas. The MCP catalog gains the resource entry and the prompt pin is updated deliberately, with ownership and parity consumers updated in the same change per ADR 0002. Earlier predecessor projections stay unchanged in meaning: one shared inverse (`tests/fixtures/reveal-comparison-projection.ts`) removes exactly the new resource and the new `nativeRevealComparison` ownership category (kept last) before the existing artwork and durable-request inverses run.

Alternative: embed the JSON in the prompt like earlier recipes. Rejected: the prompt already carries about 70 KB of recipe JSON and every load would pay for it.

### D6. Reuse across two videos

The workflow test creates two projects, builds the three landscape scenes in project A, captures them with `channel_pack_capture`, applies the pack to project B with explicit image bindings, customizes both independently and renders both. This exercises #211 rather than adding a reuse path.

## Risks / Trade-offs

- Oversized artwork relies on guidance, not enforcement (D3 baseline). Mitigation: explicit documentation, the frame sizes cover #220's bound, and the core-fit alternative is recorded.
- Short variant safe areas are conventions, not platform guarantees; they are documented as such.
- GUI slot editing evidence needs the desktop app on Matias's Windows machine; cloud runs cannot produce it. It is reported as pending, not claimed.
- Prompt pin and MCP catalog updates touch governance files that the tool-shrinking thread may also change; merge order is resolved by rebasing and re-running contract parity.

## Migration Plan

None. No persisted shape changes. Removing the feature leaves created scenes as ordinary editable components.

## Open Questions

- None. D3 resolved 2026-12-06: Matias approved the baseline intrinsic centered artwork.
