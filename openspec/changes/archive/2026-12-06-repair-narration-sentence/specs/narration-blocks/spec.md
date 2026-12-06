## MODIFIED Requirements

### Requirement: Stable native ownership and explicit detachment
Committed manifests SHALL have at most32 manifests and256 live blocks per project with globally unique block UUIDs, ordered nonoverlapping source spans, exact immutable profile/request/wording and existing correctly typed root item/asset/caption/cue references. Legacy operations that invalidate bindings MUST fail atomically. Explicit detach_narration_block SHALL remove only selected ownership metadata while preserving native content and every unrelated block byte/ID/order/provenance; removing the last block SHALL remove the empty manifest. Frozen audio track/reference/start/duration/sourceIn, owned caption text/timing and cue name/time MUST match native content; presentation-only changes preserving those snapshots SHALL remain valid. Native duplication SHALL create unowned content; splitting or moving owned intervals SHALL fail until explicit detach. Remaining spans MAY have gaps after explicit detachment, with order and exact wording preserved. No implicit resegmentation/profile propagation SHALL occur. Duration-changing sentence repair SHALL occur only through the dedicated narration sentence repair transaction, which rebinds the selected block and moves only the owned items its accepted impact plan lists; every other invalidating edit still requires explicit detach.

#### Scenario: Preserve identity through reopen and history
- **WHEN** a multi-block narration is reopened, undone and redone after the profile library becomes unavailable
- **THEN** exact block/native IDs, original/display/spoken intent and supplied ownership survive without consulting providers or the library

#### Scenario: Reject invalidating legacy edits
- **WHEN** legacy deletion/regeneration/replacement would remove or change an owned binding or owned caption/cue
- **THEN** core rejects the whole candidate with existing validation semantics and all unrelated state/history/resources stay unchanged

#### Scenario: Detach one block independently
- **WHEN** a caller explicitly detaches one block and then uses a valid legacy edit on its native content
- **THEN** only that ownership entry changes, unrelated blocks retain exact identity/provenance, and undo/redo/reopen preserve each committed generation

#### Scenario: Repair is the only duration-changing owned edit
- **WHEN** a caller changes an owned block's audio duration through a legacy edit, and separately through an acceptable sentence repair
- **THEN** the legacy edit is rejected unchanged, and the repair commits with all bindings, spans and frozen snapshots valid
