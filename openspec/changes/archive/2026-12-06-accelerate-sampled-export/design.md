## Context

Sampled visual preparation (`render_artifact::extended_visual::prepare`) composes every output frame in linear premultiplied f32, serializes it to 8-bit sRGB PAM and streams it to an FFmpeg FFV1 encoder; the final export then encodes that intermediate with libx264. Baseline profile for a 1080p frame with a full-canvas solid layer and titles: about 120 ms composition (mostly allocation/zero-fill of three 33 MB rasters and a serial full-canvas bilinear resample) and about 150 ms serialization (two `powf` calls per channel per pixel), with the encoder write serialized behind both.

## Goals / Non-Goals

Goals: large wall-clock reduction for ordinary exports on Windows and Linux; byte-identical output; no new dependencies; certified memory ceiling preserved. Non-goals are listed in the proposal.

## Decisions

### Deterministic row-band parallelism (std scoped threads)

Each parallelized pass computes every output pixel from read-only inputs, so contiguous row bands on `std::thread::scope` threads give bit-identical results. Fallible passes join every band and report the first error in row-major order, which is exactly the first error a serial loop returns. Passes under 64 Ki pixels stay on the calling thread. Workers are capped at 16 and at `available_parallelism`.

Alternatives: `rayon` (new dependency, global pool; not needed for this shape of work); SIMD rewrites of the transfer functions (risk of changing rounding, rejected for exactness).

### Exact reuse across frames

- Pixel buffers of at least 256 Ki pixels are recycled within one export. A recycled buffer is truncated to size and every pixel overwritten with the requested fill before use, so contents equal a fresh `Raster::empty` plus fill.
- A still image (`MediaType::Image`) is decoded once per export per (path, size); every decode of the same file and size yields the same bytes, and image layers were already sampled at time zero.
- Serialization is a pure function of composed pixels; when the composed raster equals the previous frame's raster (f32 equality; ±0 serialize identically and NaN never compares equal), the previous bytes are reused.
- Within serialization, a run of identical adjacent pixels reuses the previous pixel's encoding (same pure function).

### Memory ceiling

Retained reuse memory (idle buffers, cached stills, previous raster and bytes) is reclaimable. Before each visible layer draws, retained memory is trimmed to `MAX_COMPOSITION_BYTES` minus that layer's conservative live composition bytes, computed by the same arithmetic as `certify_composition_memory` (factored into a side-effect-free `composition_memory_bytes`). After each frame it is trimmed against the scene minimum. Scenes with masks, mattes or group programs, whose certification adds program memory, and single-frame intents disable retention entirely. Certification limits and admission are unchanged.

### Pipelined encoder hand-off

`SystemProcessExecutor::prepare_visual_stream` writes frames from a scoped writer thread fed by a rendezvous `sync_channel(0)`: the writer holds one serialized frame while the next is composed, so at most two serialized canvas frames are live, matching the two RGBA byte buffers certification already reserves. Order is preserved. A producer error stops production, lets the writer drain, and returns the producer error; a writer failure stops production and returns the existing `visual_prepare` render failure. Child reaping, stderr tail collection and cleanup are unchanged. Because producer and writer now overlap, when both fail the producer's error can be reported where the serial loop would have reported the write failure first; both are existing typed errors.

## Risks / Trade-offs

- Peak memory rises by the retained reuse set, bounded as above.
- Thread oversubscription with the concurrent FFmpeg encoder on small machines; still a net win on 4 cores.
- Video sources still decode one FFmpeg process per frame; video-heavy exports remain slower than real time.

## Migration / Rollback

No data or contract migration. Revert the change to roll back.
