# Upgrade Existing Auditable Claude Harness

I want to strengthen the existing auditable development harness. Do not rebuild it from scratch. First inspect the existing implementation, understand its conventions, and extend what already works.

## Core Objective

Transform the current change-logging system into a self-auditing development system where every modification is traceable, verifiable, understandable, and recoverable.

## Requirements

### 1. Evidence-Backed Change Logs
Extend individual versioned logs to record:
- Unique log ID and version.
- Change title and description.
- Files created, modified, or deleted.
- Reason and implementation details.
- Previous related log references.
- Git diff or commit references.
- Tests executed and actual results.
- Verification status.

Use explicit statuses:
- IMPLEMENTED
- TESTED
- VERIFIED
- FAILED
- REJECTED

Never claim verification without actual evidence.

### 2. Log Dependencies
Allow logs to reference:
- Previous related logs.
- Dependent implementations.
- Superseded changes.
- Related architectural decisions.

This allows agents to retrieve relevant historical context without reading every log.

### 3. Automatic Consistency Auditing
Create an auditing mechanism that checks:
- MAIN.md accuracy against the actual project state.
- Validity of referenced logs.
- Version and log ID consistency.
- Recorded modifications against Git diffs.
- Missing or undocumented changes.
- Test and verification claims against actual execution results.

Report inconsistencies instead of silently correcting historical records.

### 4. Project Snapshots
Introduce project snapshots at meaningful milestones.

Each snapshot should capture:
- Current architecture.
- Implemented features.
- Current project version.
- Known bugs and limitations.
- Outstanding tasks.
- Dependencies.
- Latest relevant log references.

The latest snapshot should help a new agent understand the project without reconstructing its entire history.

### 5. Regression Awareness
Before implementing changes:
- Identify potentially affected modules.
- Inspect their dependencies.
- Identify existing tests and previously fixed bugs.
- Consider historical changes that could be affected.

After implementation:
- Run relevant tests.
- Run regression tests.
- Record actual results.
- Identify failures introduced by the modification.

### 6. Safe Rollback
Provide a recovery mechanism using Git.

Record sufficient information to identify:
- The original state.
- The affected files.
- The relevant commit or baseline.
- Related dependencies.
- Safe rollback instructions.

Never perform destructive Git operations automatically. Require explicit approval before reverting user changes or altering existing history.

### 7. Independent Auditor
Separate implementation responsibilities from auditing responsibilities.

The auditor must independently inspect actual file changes, Git diffs, test results, log integrity, and project consistency.

It must not blindly trust the implementation agent's descriptions.

Produce one of three verdicts:
- PASS
- NEEDS REVISION
- REJECTED

The auditor must explain its findings and identify supporting evidence.

## Architecture Rules

1. Preserve the existing MAIN.md as the central project index.
2. Preserve individual versioned Markdown logs.
3. MAIN.md must reference the current working progress and relevant logs.
4. Historical logs must be append-only. Corrections require new entries referencing the original records.
5. Avoid duplicating historical information inside MAIN.md.
6. Keep the system lightweight, agent-friendly, and easy to navigate.
7. Prefer deterministic scripts and native tooling over unnecessary LLM calls.
8. The harness must work independently of Claude or any connected AI agent.
9. All core functionality must remain usable through native scripts or CLI commands.
10. Do not introduce unnecessary frameworks, databases, or infrastructure.

## Implementation Workflow

1. Inspect the existing harness and documentation.
2. Identify what is already implemented.
3. Identify missing capabilities.
4. Propose an incremental implementation plan.
5. Implement improvements without breaking existing conventions.
6. Test the harness independently of an AI agent.
7. Perform an audit of your own implementation.
8. Update MAIN.md and generate appropriate change logs.
9. Document how future agents should interact with the upgraded harness.

## Important Constraints

- Do not overwrite existing historical records.
- Do not fabricate test results or verification evidence.
- Do not mark unverified changes as verified.
- Do not silently modify unrelated files.
- Do not introduce unnecessary complexity.
- Preserve backward compatibility wherever practical.

**Success Criteria:** A completely new Claude Code session should be able to inspect MAIN.md, understand the current project state, navigate relevant historical logs, make changes, verify them, document them, and audit its own work without relying on previous conversation context.

The harness must remain functional even when Claude Code and all AI agents are disconnected.
