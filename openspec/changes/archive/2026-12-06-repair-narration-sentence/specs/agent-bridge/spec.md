## ADDED Requirements

### Requirement: Agent-reachable narration sentence repair
The bridge SHALL expose sentence repair through the MCP tools `narration_repair_prepare`, `narration_repair_result`, `narration_repair_accept`, `narration_repair_discard` and the read-only `narration_repair_reconcile`, and through uniquely named additive headless operations, with structural schemas that agree with the canonical `narration-repair-v1` fixture, the headless protocol catalog and the MCP surface catalog. `narration_repair_prepare` SHALL run as a cancellable process-local job, without changing the shared job schema; `narration_repair_result` SHALL return for that job the repair ID, impact plan and acceptability, and when preview is requested the job SHALL deliver the review through the existing job artifact resource. Accept and discard SHALL be write tools; accept takes the repair ID and expected revision, discard takes the repair ID. Repair sessions are process-local and expire with the existing preview retention; they are not durable across bridge restarts. Existing tools, resources and catalog entries MUST keep their meaning.

#### Scenario: Repair a sentence end to end through MCP
- **WHEN** an MCP client prepares a repair with preview, polls the job, inspects the plan and artifact, and accepts at the returned revision
- **THEN** the project advances by one revision with the repaired block, and a following discard of the same repair ID fails without change

#### Scenario: Reject malformed or unknown repair calls
- **WHEN** a client sends input violating the published schema, an unknown or expired repair ID, or a non-acceptable plan to accept
- **THEN** the bridge returns a typed error before any provider call or project mutation
