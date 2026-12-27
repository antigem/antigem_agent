# AntiGem Agent evidence

[Progress](progress.md) · [Roadmap](ROADMAP.md) · [Acceptance cases and benchmarks](docs/12-acceptance.md) · [Simulation guide](docs/14-offline-testing.md)

This log records what was actually observed. Link entries from [progress.md](progress.md). Keep one entry per distinct scope or run group. Planning evidence can close a design step. It cannot establish a passing implementation, provider compatibility or device performance.

## Records

<a id="review-001"></a>

### REVIEW-001 · 2026-12-27 · P00 exit

**Result — accepted for design scope.** The owner answered the six architecture questions. The [decision sheet](DECISIONS.md#accepted-p00-decisions) records those answers and the earlier license choice. The design review compared the [host matrix](docs/11-integration.md#execution-ownership), [core ports](docs/01-core.md#contract-families), [permission policy](docs/06-safety.md#user-policy), [offline contract](docs/14-offline-testing.md) and [first-turn fixture](examples/first-turn.md).

| P00.E question | Responsible component and failure behavior |
| --- | --- |
| Who sends the request? | One Rust session on the selected host freezes the destination, content, attempt budget and route. The transport reports delivery status. Uncertain sends are reconciled before a retry. |
| Who edits the file? | A workspace adapter on the execution host applies only the approved revision-bound change. A conflicting edit invalidates the approval. |
| Who approves? | The trusted CLI or Kotlin UI presents the exact action. Rust enforces the decision with the host’s current grants. A read alone never grants permission to upload its result. |
| Where are credentials held? | A scoped host vault binds credentials to the approved destination. The engine uses handles. The isolated test host supplies synthetic credentials only. |
| Who owns the session? | Rust owns the running API turn, effect journal and SQLite schema on the execution host. Kotlin retains the app’s separate draft and queue lifecycle. Existing agents retain their native session identities. |
| Who handles a linked operation? | The existing Go bridge checks the peer and named capability, then routes to the bound host. Lost access cannot redirect a write to the local project. |

**Offline design review.** [DESIGN-001](#design-001) defines the two-file scenario. The scripted peer and the synthetic grant allow one read and a separately approved patch. Denial, withheld disclosure, stale approval, duplicate delivery, partial arguments and interrupted writes have explicit expected outcomes. The design requires no provider key, external agent installation or external network for this scenario.

**Baseline review.** [P00.4](docs/12-acceptance.md#p00-baseline) fixes the comparison inputs, minimum ARM32 behavior, optional dependencies and hardware evidence gaps. Concrete network bindings, SQLite linkage and validated compiler and device support remain measurement tasks in later phases.

**Limits.** No executable test applies to P00. No build, test, installation, live API call, device run or benchmark was performed. No P01–P20 result is claimed. The next evidence should come from P01 replay and duplicate-delivery cases when implemented and authorized.

<a id="design-001"></a>

### DESIGN-001 · 2026-12-27 · P00.3 and P00.T

| Field | Record |
| --- | --- |
| Scope | Review of the design documents only |
| Scenario | [First coding turn](examples/first-turn.md) specifies two files, a private canary, user intent, a patch and expected effects. |
| Peer behavior | [Offline scenarios](examples/offline-scenarios.md) define request matching, approval, refusal, interruption and restart variants. |
| Isolation | [Offline runner design](docs/14-offline-testing.md) specifies synthetic identities, temporary data, no external services, virtual time and reproducible fault scheduling. |
| Outcome | The baseline fixture and test design exist. No executable test or implementation has run. |
| Remaining | Implement P01’s runner after P00 decisions. Add actual codec, filesystem and persistence evidence as P02–P04 land. |

## Recording a result

Give the next entry a stable heading such as `RUN-001` or `REVIEW-001`. Keep reports local and sanitized. Link the summary from the handoff. Include a reason for failures, exclusions and blocked checks. Retain the earlier entry when a later one supersedes it.

| Field | What to record |
| --- | --- |
| Date and scope | Phase and step IDs, revision or working-tree state, target, feature set and host or adapter identity |
| Type | Design review, source review, offline simulation, benchmark, local model, live provider, native CLI or device observation |
| Reproduction | Authorized action actually performed, case IDs, fixture revision, seed and schedule when relevant. Omit secrets. |
| Observations | Expected and actual outcome, required cases passed/failed/blocked, skipped cases and reason. Include first failing step. |
| Limits | Untested targets, capabilities, versions or evidence invalidated by subsequent changes |
| Result | Passed offline, failed, blocked, out of scope or externally confirmed for the exact feature tested. Give measured units and baseline for benchmarks. |
| Follow-up | Recovery, smallest next action, sanitized artifact reference and previous record if superseded |

Use the [A01–A22 acceptance cases](docs/12-acceptance.md#acceptance-scenarios) and [B01–B10 workloads](docs/12-acceptance.md#workload-set) where applicable. A simulated provider and a real account should have distinct records. Never count a missing required case as a pass. For an exit review name the specific delivered scope and link the supporting records.
