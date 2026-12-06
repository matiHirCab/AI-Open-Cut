## ADDED Requirements

### Requirement: Atomic schema49 narration repair record adoption
Project schema 49 SHALL allow an optional bounded `repair` record on each stored narration block, holding the timing policy, fit action, previous display text and previous asset ID. Supported schema 1..48 current state and retained undo/redo generations SHALL deterministically migrate with no repair records under the existing locked recoverable migration, preserving every other byte of meaning. EditDraft v2 envelopes SHALL keep their existing version and shape; the repair transaction SHALL NOT become a draft or batch EditOperation. A repair record on an older schema, a malformed record, a record whose previous asset is not retained by any generation, or an unknown future schema MUST fail closed before authoritative publication.

#### Scenario: Migrate schema48 generations
- **WHEN** schema 48 or older current, undo and redo generations are opened or edited
- **THEN** they adopt schema 49 with no repair records and all narration manifests, media and history behave exactly as before

#### Scenario: Reject forged or future repair metadata
- **WHEN** a repair record appears on schema 48 or older, is malformed or oversized, or the project declares a future schema
- **THEN** the whole open or edit fails without rewriting project, history, draft or media
