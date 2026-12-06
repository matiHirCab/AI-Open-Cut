# Specification approval

2026-12-06 21:08 UTC: Matias (CODEOWNER) explicitly approved the proposal, design, delta specs and tasks as written, via the project thread decision card "Approve as written". No executable file had changed before approval. This is not conformance, merge or deployment authorization.

Approved SHA256:

```text
proposal.md 62905648b11bf86acd831f41049a3966dbddb9d01ffa7f713c10d8ed83d95fec
design.md e7241c5660ad75972b2ad1e3af5d33d3eaad043769df49974205f59c62f9909d
tasks.md 854fcc9ad86bc09c6e4927d0732ff8a7f3550347c6a85c677f97a16fef2159aa
specs/agent-bridge/spec.md b28858dc58e471996c5279558008502c7907850a34fbdb1a4586ee7396bc0773
specs/narration-blocks/spec.md ce9d5520dd39bb1b2647839fedbf9e2d209f214e5005c335e2347acb2376f664
specs/narration-sentence-repair/spec.md 7c389d6acd3fa5914ad6a32765aeb38df3b3c8b4a48ff3ab2b7d371b1198c985
specs/project-persistence/spec.md e366eec1c21e9315b61dffc0fd7c0a82ee7d4dcb4d102f26ce065f5a5a1d9680
```

Task checkbox updates track observed completion and do not change approved behavior. Any material behavioral change needs another explicit approval before code.

## Implementation precision notes (pending Matias's acknowledgement on the PR)

These refine the approved artifacts without changing the user-visible outcome. They are listed so the reviewer can accept or reject each one explicitly.

1. MCP surface: five tools instead of three. `narration_repair_prepare` returns a standard job (kind `preview_range` with a review artifact, or `tts` when `preview` is `false`), so the plan is read with the added read-only `narration_repair_result`; `jobSchema` is unchanged. The read-only `narration_repair_reconcile` resolves an uncertain accept, mirroring narration block publication. Tool definitions live in `contracts/narration-repair-v1.json`, not in `mcp-surface-v1.json`. The agent-bridge delta spec was amended to name these five tools so the archived living spec matches the code.
2. Previous asset retention: the record names `previousAssetId`. Accept removes the previous asset from current state unless a draft still references it; retained undo history keeps its bytes until normal eviction, so undo restores the original audio. Validation does not require the previous asset to stay present, because that would break projects after history eviction.
3. Channel style pack capture accepts schema49 sources (delta `specs/channel-style-packs/spec.md`). Without it, capture would reject every project after this schema bump.
4. Drafts: EditDraft v2 snapshots carry no narration manifests (existing narration-blocks behavior), so a repair record cannot appear in a draft. Forged and future coverage is for current state and retained history.
5. Preview range is clipped to the candidate's duration, so a shorter keep-timing replacement at the end of the timeline still renders.
