# Reveal, comparison and verdict scenes

`native-reveal-comparison-v1` is read-only example data for three editable scenes. The canonical file is `contracts/native-reveal-comparison-v1.json`. Agents read it from the MCP resource `opencut://recipes/native-reveal-comparison-v1`; the `create_motion_graphics` prompt points to it. Nothing runs on retrieval and no tool is added.

## Scenes and layouts

Each scene has a `landscape` (1920x1080) and a `short` (1080x1920) variant, 3000 ms at 30 fps. Every variant is a list of ordinary edit operations: `component_create`, `component_define_slots`, `add_component_instance` and, for the reveal, a `set_animation_channels` fade on the instance (0 to 1 over 400 ms).

| Scene | Slots |
| --- | --- |
| `reveal` | `title` (1-60), `subtitle` (1-120), `subtitle_hidden`, `artwork`, `background_color`, `accent_color`, `frame_color`, `title_color` |
| `comparison` | `heading` (1-60), `heading_hidden`, `current_label` / `redesigned_label` (1-24), `current_artwork` / `redesigned_artwork`, `current_accent` / `redesigned_accent`, `background_color`, `divider_color` |
| `verdict` | `verdict` (1-120), `cta` (1-40), `cta_hidden`, `artwork`, `background_color`, `panel_color`, `frame_color`, `text_color`, `cta_color` |

## Using it

1. Read the project state for its revision, overlay track and managed image assets.
2. Pick a scene and variant. Replace `$overlay` with the overlay track id, `$artwork` with a managed image id, and `$artwork_alt` (comparison only) with the redesigned image id.
3. Submit the operations in one `timeline_batch_edit` with the current `expectedRevision`. It is one undo step; a stale revision, locked track, unknown or non-image asset or out-of-range text rejects the whole batch.
4. Customize with `component_instance_update`. It replaces the instance's whole `slotValues` map, so include every override you want to keep; `{}` restores defaults.

## Safe areas, text and artwork

- Safe areas: landscape x 96-1824, y 54-1026; short x 60-1020, y 220-1540 (top and bottom kept clear for platform UI). These are conventions, not platform guarantees.
- Every text box uses word wrap with `fit: shrink`, so long text shrinks and wraps inside its box. Nothing is cut off; if even size 1 cannot fit, the whole text is kept and render diagnostics report overflow.
- Artwork is centered at its own pixel size (anchor 0.5, scale 1) in frames of at least 560x560, with no crop or mask. Transparent pixels show the frame color. Smaller images are not upscaled. Check an image's width and height first and prepare anything larger than its frame, for example with artwork preparation (`docs/artwork-preparation.md`, capped at 512x512).

## Comparison sides

The two sides have fixed ids, `current` and `redesigned`, each with its own label, artwork and accent slot. To swap images, update both artwork slots explicitly in one `component_instance_update`. Pairings are never inferred, so project state always shows which asset each side uses.

## Reusing in another video

Capture the built component with the channel-pack operations (`docs/channel-style-packs.md`), then apply the pack to the second project with an explicit image binding for the default artwork. Each project then edits its own copy.

## Verification

- `cargo test -p opencut-editor-core --test native_reveal_comparison`: recipe shape, safe areas, atomic builds, independent instances, swap without cross-wiring, text bounds, failures and history.
- `vitest run --config vitest.unit.config.ts tests/native-reveal-comparison.test.ts` (from `apps/agent-bridge`): resource and prompt discovery and catalog inverses.
- `OPENCUT_HEADLESS_PATH=<built headless> OPENCUT_ALLOWED_FONT_DIRS=<font family dir> bun run tests/native-reveal-comparison-workflow.ts`: real FFmpeg frames and ranges for all six variants with independent pixel checks, plus two-project reuse.

Desktop slot editing is the existing instance-slot panel; it has not been verified for these scenes in an installed desktop app.
