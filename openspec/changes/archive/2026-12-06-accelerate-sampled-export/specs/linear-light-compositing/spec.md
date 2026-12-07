## ADDED Requirements

### Requirement: Output-identical bounded sampled preparation acceleration
Sampled visual preparation SHALL produce byte-identical intermediate and exported output, and identical typed failures, to serial per-frame preparation for the same project, request, toolchain and FFmpeg. Parallel per-pixel passes MUST compute every pixel from read-only inputs and MUST report the first failure in row-major order. Cross-frame reuse MUST only reuse results that are pure functions of identical inputs: recycled pixel buffers MUST be fully overwritten before use, a still image MAY be decoded once per export for each path and decoded size, and a frame whose composed pixels equal the previous frame's MAY reuse the previous encoded bytes. Frames MUST reach the encoder in order. Memory retained for reuse MUST be reclaimed before each layer draws so that it never exceeds the certified composition-memory ceiling less that layer's certified live composition bytes; scenes whose certification adds mask, matte or group program memory, and single-frame intents, MUST NOT retain reuse memory. Certification limits, admission, error codes and retryability MUST remain unchanged.

#### Scenario: Export the same project with and without acceleration
- **WHEN** a project with a full-canvas solid, a video, a still image and static and timed titles is exported at 1080p
- **THEN** the exported file is byte-identical to the serial implementation's export and every frame composed on parallel bands equals its serial composition

#### Scenario: Report the first invalid pixel deterministically
- **WHEN** parallel composition encounters invalid premultiplied pixels in more than one row band
- **THEN** the returned typed failure is the one the serial row-major loop would return first

#### Scenario: Reuse unchanged frames and still images exactly
- **WHEN** consecutive frames compose to identical pixels and an image layer is visible on many frames
- **THEN** the image is decoded once, the unchanged frame's bytes equal a fresh serialization, and a changed frame is serialized again

#### Scenario: Keep retained reuse memory inside the certified ceiling
- **WHEN** a layer whose certified live composition bytes leave less headroom than the retained reuse memory is about to draw, or the scene uses masks, mattes or group programs
- **THEN** retained reuse memory is reduced to fit that headroom, or nothing is retained, and output remains unchanged

#### Scenario: Preserve encoder failure behavior
- **WHEN** the sampled encoder exits early or a frame fails to compose
- **THEN** the existing typed `visual_prepare` or composition failure is returned, the child is reaped, and no artifact is published
