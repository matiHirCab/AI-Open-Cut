## Why

Issue #212 (CW-CP2, parent #206) asks for a fast way to produce a reveal, a labeled current-versus-redesigned comparison and a verdict/CTA scene with consistent, editable styling. Today an agent must hand-compose these from the hero card, motif pack and role/team examples on every video. #211 (channel style packs) is merged, so captured scenes can now be reused across videos without a new template engine.

## What Changes

- Add one versioned, read-only, original example `native-reveal-comparison-v1` containing three bounded scene recipes: `reveal`, `comparison` and `verdict`. Each recipe has a landscape (1920x1080) and a short (1080x1920) variant built only from ordinary native shape, text, media and component records.
- Each recipe exposes existing typed slots only: text (`text.document`), managed image (`media.asset`), solid palette colors (`shape.fill.color`, `text.color`) and visibility (`visual.hidden`). No new slot property, renderer feature, solver or executable template.
- Long text uses the existing opt-in text layout (`bounds`, `wrap: word`, `fit: shrink`) inside documented safe areas, so long labels shrink and wrap with no clipping or silent truncation; text slot length limits stay explicit.
- Artwork leaves use center anchors (0.5, 0.5) at scale 1 inside fixed frames sized at least 560x560, so any transparent managed image up to 512x512 (the #220 preparation bound) is shown whole and centered, never cropped. Oversized artwork is documented as unsupported and detected by the guidance before submission (see design D3 and the open decision).
- The comparison recipe has two fixed sides with stable ids `current` and `redesigned`, each with its own label, artwork and accent slots. Swapping or replacing artwork is one `component_instance_update` that rewrites only the named slots, so the label-to-asset pairing stays explicit and inspectable.
- Reach from the agent: a new read-only MCP resource `opencut://recipes/native-reveal-comparison-v1` serves the canonical JSON on demand, and the existing `create_motion_graphics` prompt gains a single short pointer line. No new MCP tool is registered, so the tool list does not grow.
- Reuse across two videos is demonstrated through the existing channel-pack capture/apply operations (#211), not a parallel mechanism.

## Capabilities

### New Capabilities

- `reveal-comparison-scenes`: bounded original reveal, comparison and verdict/CTA scene recipes, their discovery resource, editable slot surface, layout variants, artwork/long-text handling and lifecycle/native evidence.

### Modified Capabilities

None. `native-hero-card`, `native-motif-pack`, `native-role-team`, `component-definitions`, `advanced-text-layout`, `channel-style-packs` and `desktop-instance-slots` keep their requirements; this capability composes them.

## Non-goals

- No new renderer behavior, image fit mode, project schema bump or migration (unless the open artwork decision in design.md selects the core fit option, which would need a separate approved change).
- No automatic background extraction, automatic fact checking (for example Pokemon facts), engagement guarantee, copyrighted or third-party artwork bundle, network download or paid provider.
- No new MCP tool, headless operation, error code or provider option. No change to #191 ownership or to existing recipe bytes beyond the one prompt pointer line.
- No installed-desktop or portable-performance claim from cloud evidence.

## Impact

- Compatibility surfaces: one additive MCP resource (catalog entry), one additive canonical fixture `contracts/native-reveal-comparison-v1.json` with an ownership entry, and one appended guidance line in the existing prompt (prompt pins updated deliberately). All additive; nothing removed, renamed or narrowed.
- Layers: canonical fixture under `contracts/`; bridge resource registration and prompt line in `apps/agent-bridge`; Rust scenario tests in `crates/editor-core/tests`; native workflow script in `apps/agent-bridge/tests`; docs. No editor-core production code change is expected; if one becomes necessary, work stops for re-approval.
- Dependencies: #211 merged. Uses #220 artwork preparation (PR #229) only as the recommended way to prepare transparent artwork; the recipes do not require it.
