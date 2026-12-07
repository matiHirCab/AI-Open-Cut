# creator-mcp-tools Specification

## Purpose
Agent-reachable MCP tools for narration blocks, channel style packs and short candidate planning, published as a separate compact catalog (contracts/creator-mcp-tools-v1.json) that reuses the existing transport parsers and canonical errors.
## Requirements
### Requirement: Creator workflows are registered as compact MCP tools
The bridge SHALL register the tools narration_blocks_plan, narration_blocks_preview, narration_blocks_preview_result, narration_blocks_commit, narration_blocks_reconcile, narration_blocks_discard, channel_pack_list, channel_pack_get, channel_pack_capture, channel_pack_update, channel_pack_import, channel_pack_apply and short_candidates_plan on every MCP server it creates. Their annotations and structural input and output schemas MUST equal the canonical catalog contracts/creator-mcp-tools-v1.json, and their names MUST be disjoint from contracts/mcp-surface-v1.json. Output schemas SHALL NOT inline native component or channel package schemas; such payloads SHALL be declared as opaque objects and validated by the existing transport parsers. The serialized tools/list entries for these tools MUST stay under 64 KiB. Existing tools SHALL remain unchanged.

#### Scenario: Catalog agreement
- **WHEN** the creator tools are registered
- **THEN** their normalized definitions equal the creator catalog, and no name appears in the base MCP surface

#### Scenario: Compact listing
- **WHEN** a client lists tools
- **THEN** all 13 creator tools are present and their combined entries are smaller than 64 KiB

### Requirement: Narration blocks over MCP
narration_blocks_plan SHALL call the existing narration workflow plan without synthesis or project change. narration_blocks_preview SHALL accept a plan and optional groupId and start one process-local job of kind tts that runs the existing workflow preview; job status, progress and cancellation SHALL use the existing job tools. narration_blocks_preview_result SHALL return, for a retained job, its status (running, completed or failed), the groupId once known, per-block preview tokens, readiness and any failure using the canonical error shape; an unknown job MUST fail with JOB_NOT_FOUND. A failure before a group exists MUST still leave a failed, inspectable result. narration_blocks_commit, narration_blocks_reconcile and narration_blocks_discard SHALL call the existing workflow with unchanged semantics: one publication per ready group, no automatic retry, and uncertain groups require reconcile or explicit abandon. Groups and preview results SHALL be shared by all MCP sessions of one bridge process, and at most 16 preview results SHALL be retained.

#### Scenario: Plan, preview, commit
- **WHEN** an agent plans text, previews the plan, waits for the job to complete and commits the group to a track
- **THEN** exactly one core commit runs, the manifest is returned, and a second commit of the same group fails with VALIDATION_FAILED

#### Scenario: Preview fails before a group exists
- **WHEN** a preview is started with an invalid plan
- **THEN** the job fails and the preview result reports status failed with the canonical error and no groupId

#### Scenario: Discard and unknown groups
- **WHEN** a ready group is discarded and then discarded or reconciled again
- **THEN** the first call succeeds and later calls fail with VALIDATION_FAILED without core effects

### Requirement: Channel style packs over MCP
Each channel_pack tool SHALL build the same closed headless request as the channel CLI, validate it with the existing channel request schema before any core call, and validate the response with the existing result schema. channel_pack_get with asPackageJson SHALL return the saved package as portable JSON text that channel_pack_import accepts unchanged. channel_pack_import MUST reject packages over 8 MiB with INVALID_ARGUMENT before any core call. Core failures SHALL keep their stable code and retryability.

#### Scenario: Canonical requests
- **WHEN** each canonical channel request is issued through its tool
- **THEN** the core receives exactly that request

#### Scenario: Export and import round trip
- **WHEN** a pack is read as package JSON and imported under a new name
- **THEN** the import request carries the exported JSON unchanged

#### Scenario: Rejected input
- **WHEN** an import exceeds 8 MiB or a capture carries an unknown field
- **THEN** the call fails and no core request is made

### Requirement: Short candidate planning over MCP
short_candidates_plan SHALL run the existing planner with the same input contract and return its success result without managed paths. Planner failures MUST map to canonical error codes: input and limit to INVALID_ARGUMENT, source to VALIDATION_FAILED, stale to REVISION_CONFLICT, internal to INTERNAL_ERROR; core errors SHALL keep their code.

#### Scenario: Plan from approved transcript
- **WHEN** a valid canonical planning input is submitted for an unchanged source
- **THEN** the plan is returned, contains no managed path, and only resolve_asset_input reads occur

#### Scenario: Stale source
- **WHEN** the source revision differs from the approved input
- **THEN** the call fails with REVISION_CONFLICT and is not retryable

