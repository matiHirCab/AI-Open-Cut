## Why

Export of an ordinary 1080p project is far slower than real time. Measured on a 4-core Linux container at commit b350b5c (`cargo build --release -p opencut-headless`, FFmpeg 6.1.1): a 4 s clip with one title took 9.6 s, a 10 s clip with a solid background and two titles took 91.6 s, and a 10 s clip with a video, a still image and a title took 174 s. Profiling shows the time is spent in native sampled visual preparation, not in the final H.264 encode: every output frame allocates and zero-fills several full-canvas f32 rasters, converts the whole canvas to sRGB serially, resamples and composites full-canvas layers on one thread, relaunches FFmpeg to decode the same still image, and re-encodes frames whose composed pixels did not change.

## What Changes

- Run the per-pixel passes of sampled preparation (layer resampling, source-over composition, linear-to-sRGB serialization, RGBA-to-linear loading) on deterministic row bands across available CPU cores, with results and first-error reporting identical to the serial row-major loop.
- Reuse exact work across the frames of one sampled export: recycle full-size pixel buffers (always fully refilled), decode each still image once, and reuse the previous frame's encoded bytes when the composed pixels are bit-identical.
- Overlap composition of the next frame with the encoder consuming the previous one through an in-order rendezvous hand-off.
- Bound all retained reuse memory by the existing certified composition-memory ceiling; scenes that certify mask, matte or group program memory retain nothing.

## Capabilities

### New Capabilities

None.

### Modified Capabilities

- `linear-light-compositing`: add a requirement that sampled preparation acceleration is output-identical and stays within the certified composition-memory ceiling.

## Impact

`crates/editor-core` render artifact preparation and the system process executor's sampled visual stream only. No public request, response, error, project, schema, MCP or provider contract changes; no persisted data changes. Output files are byte-identical to the previous implementation for identical inputs, toolchain and FFmpeg. Rollback is a plain revert.

## Non-goals

- Changing encoder presets, CRF, pixel formats or any output byte.
- Replacing per-frame seek decoding of video sources with a streaming decoder. It is the largest remaining cost for video-heavy projects and needs its own frame-selection conformance work; it is a follow-up change.
- Skipping composition for frames whose scene evaluation is unchanged, GPU composition, or removing the lossless intermediate.
- Changing certification limits, admission or error codes.

## Measured result

Same container, release `opencut-headless`, rebased on main f7a5839, outputs byte-identical (MD5) to main:

| 1080p30 export | main | this change | speedup |
| --- | --- | --- | --- |
| 4 s, one title | 10.3 s | 5.3 s | 1.9x |
| 10 s, solid background + two titles | 95.8 s | 23.5 s | 4.1x |
| 10 s, 5 s video + 5 s still image + title | 167.0 s | 93.5 s | 1.8x |
