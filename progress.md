# AntiGem Agent progress

[Roadmap checklists](ROADMAP.md) · [Decisions](DECISIONS.md) · [Evidence](evidence.md) · [Agent instructions](AGENTS.md)

## Resume here

**2026-12-28 · P20 paused at owner request · resume on the next PC**

| Measure | Current state |
| --- | --- |
| Phases accepted | **20 / 21** for standalone scope |
| Local phase commits | **20** phase completions, one P00 design addendum and a separate partial P13 checkpoint. Owner handles all pushes. |
| Numbered work steps completed | **64 / 66** for standalone scope |
| Implementation and release steps after P00 | **60 / 62** |
| Offline checks | P00 design documented. **19 / 20** executable phase checks passed. |
| Real-world evidence | Live services, external agents, linked hosts and devices unconfirmed. |

**Next** — Resume P20.T, P20.2, the measurements in P20.4 and P20.E. Start with [the PC handoff](#p20-transfer). P13–P19 are committed and accepted for standalone scope. No test or build is running on the previous machine.

**Scope** — Standalone Rust. Keep Kotlin, Go, app migration and actual linked-device integration deferred. Track their open checkboxes separately.

**Long-chat requirement** — Apply the [D07 memory plan](docs/16-memory-budget.md) across all later producers. See [P04 results](evidence.md#run-004) and repeat the applicable A23 and B11 scenarios.

## Phase ledger

Open a phase ID for its exact steps. Work counts include numbered tasks only. The offline and exit columns track separate checkboxes. Each accepted phase needs a dated handoff and evidence appropriate to its scope.

| Phase | Deliverable | Work | Offline | Exit | State |
| --- | --- | ---: | --- | --- | --- |
| [P00](ROADMAP.md#p00) | Scope and ownership | 4/4 | [Designed](evidence.md#design-001) | [Reviewed](evidence.md#review-001) | Accepted |
| [P01](ROADMAP.md#p01) | Rust workspace and replay engine | 3/3 | [Passed](evidence.md#run-001) | Reviewed | Accepted |
| [P02](ROADMAP.md#p02) | First codec and request preview | 3/3 | [Passed](evidence.md#run-002) | Reviewed | Accepted |
| [P03](ROADMAP.md#p03) | Safe reads and patch | 3/3 | [Passed](evidence.md#run-003) | Reviewed | Accepted |
| [P04](ROADMAP.md#p04) | Durable CLI and phone feasibility | 3/3 | [Passed](evidence.md#run-004) | Reviewed | Accepted |
| [P05](ROADMAP.md#p05) | Provider coverage and configuration | 4/4 | [Passed](evidence.md#run-005) | Reviewed | Accepted |
| [P06](ROADMAP.md#p06) | Hooks, commands and jobs | 3/3 | [Passed](evidence.md#run-006) | Reviewed | Accepted |
| [P07](ROADMAP.md#p07) | Image input, generation and editing | 3/3 | [Passed](evidence.md#run-007) | Reviewed | Accepted |
| [P08](ROADMAP.md#p08) | Memory, context and /btw | 3/3 | [Passed](evidence.md#run-008) | Reviewed | Accepted |
| [P09](ROADMAP.md#p09) | Live MCP and cache behavior | 3/3 | [Passed](evidence.md#run-009) | Reviewed | Accepted |
| [P10](ROADMAP.md#p10) | Code and Hybrid modes | 3/3 | [Passed](evidence.md#run-010) | Reviewed | Accepted |
| [P11](ROADMAP.md#p11) | Skills and plugin imports | 3/3 | [Passed](evidence.md#run-011) | Reviewed | Accepted |
| [P12](ROADMAP.md#p12) | Rust children and coordinator | 3/3 | [Passed](evidence.md#run-012) | Reviewed | Accepted |
| [P13](ROADMAP.md#p13) | ACP agent for external editors | 3/3 | [Passed](evidence.md#run-013) | Reviewed | Accepted |
| [P14](ROADMAP.md#p14) | Embedded AntiGem backend | 3/3 | [Passed](evidence.md#run-014) | Reviewed | Accepted |
| [P15](ROADMAP.md#p15) | ACP client and agent profiles | 3/3 | [Passed](evidence.md#run-015) | Reviewed | Accepted |
| [P16](ROADMAP.md#p16) | Existing native integrations | 3/3 | [Passed](evidence.md#run-016) | Reviewed | Accepted |
| [P17](ROADMAP.md#p17) | Agent MCP server | 3/3 | [Passed](evidence.md#run-017) | Reviewed | Accepted |
| [P18](ROADMAP.md#p18) | Same-chat switching | 3/3 | [Passed](evidence.md#run-018) | Reviewed | Accepted |
| [P19](ROADMAP.md#p19) | Additional runtimes and linked hosts | 3/3 | [Passed](evidence.md#run-019) | Reviewed | Accepted |
| [P20](ROADMAP.md#p20) | Release review per target | 2/4 | [Incomplete](evidence.md#run-020c) | Open | Evidence pending |

## How to count progress

1. The checkboxes in [ROADMAP.md](ROADMAP.md) are authoritative. A numbered ID such as **P09.2** covers the complete paragraph. For partial work, leave it open and record the completed parts and exact remainder in the handoff. Split a large step into stable substeps if useful. Count the parent once when all parts are done.
2. **Pxx.T** records the phase’s offline requirement. P00.T is a design specification. For P01–P20, check the box only for a recorded passing run with all required cases for the declared scope. A test plan, an unrun suite and a blocked run cannot count as a pass.
3. **Pxx.E** records the exit review. Close it when work, applicable evidence, limitations and recovery have been reviewed for the named target. Record exclusions explicitly. Keep separate review entries for additional targets and repeated P20 releases. Never infer phone, external CLI or live provider results from an offline pass.
4. Update the affected ledger row, totals, date and next action together. Counts measure finished tasks, not elapsed effort. Preserve stable IDs. If a top-level task is added, update its denominator and record the scope change. When a regression invalidates an earlier result, reopen the affected boxes, adjust counts and link the old evidence.
5. Follow the [local commit rule](AGENTS.md#local-phase-commits). Include the accepted state, commit subject and handoff in the phase commit. If Git fails, keep the working copy marked **Commit pending** until the local commit succeeds. Resolve the actual commit ID from local history. A push is never required for completion.

Use **Planned**, **Active**, **Evidence pending**, **Blocked**, **Accepted** or **Reopened**. Use Blocked only when a specific missing input or dependency prevents further work on the step. Missing API credentials do not block offline work.

## Handoff history

Keep the latest entry first. Leave older facts intact and supersede them in a new entry when needed.

<a id="p20-transfer"></a>

### 2026-12-28 · P20 PC transfer checkpoint

**Local commit** — `P20 WIP: Checkpoint Linux release gate and remaining verification for PC transfer`. The owner explicitly requested this partial checkpoint before leaving. P20 is still open. Do not amend this commit. Keep the completion commit separate.

**Completed** — P20.1 froze the [scope](sim/release-scope.json), dependency inventory and claims for Linux x86_64. P20.3 added `antigem sessions PRIVATE transcript ID` and verified recovery from interrupted work, actual schema-9 refusal of the upgraded schema-12 store and restoration into a separate directory. Both Linux workspace configurations passed 115 tests. See [RUN-020c](evidence.md#run-020c) for the successful checks and the incomplete run.

**On the next PC**

1. Use this repository with its Git history, including `d6d2e34`. Read [AGENTS.md](AGENTS.md), [P20](ROADMAP.md#p20) and the [reproduction commands](docs/release.md#repeat-the-review). Use Linux x86_64 with a private loopback-only guest for the independent network audit. Prepare the locked main, SDK and historical build dependencies before disconnecting. No API credentials are required.
2. Keep the source and scripts together. The tested input digest was `8be66b4b87a4c4aa455bfc193e58baa3fae99a82a680453075058f5884451dfe`. Build outputs under `target/` are machine-local. Regenerate the candidate builds, rollback report, idle measurements and all 15 feature measurements there. The first PC's feature comparison was stopped during the Rhai build. Rerun it from the start.
3. Run the [full sequence](docs/release.md#repeat-the-review) without competing compiler jobs. The 100-child test hit the 60-second limit once, then passed alone in 53.77 seconds at seed 37. The second traced suite was stopped during B11. Restart the full audit. After it passes, run `cargo sim phase P20`, `cargo sim all` and `cargo sim release` untraced. Preserve all 144 cases, zero external attempts and zero real spend. Run `sim/summary.py`, `sim/mcp_bench.py` and `sim/workflow_bench.py` separately using Python 3 with `-B`.
4. Run `python3 -B sim/release_record.py`. Inspect `target/sim/review.json` and `third-party.md`. Save the reviewed, content-free record as `docs/releases/linux-x86_64.json` and refresh the notice inventory. Finalize the workload map, measured costs, limitations, release decision and ledgers. Accept P20 only after these checks pass. Commit locally without pushing. Never modify the sibling app or claim live interoperability.

### 2026-12-28 · P20 verification checkpoint

- CLI builds, the cross-version rollback, the two 115-test Linux workspace runs and operator checks passed. The initial traced release timed out in the final child-pressure case. [RUN-020b](evidence.md#run-020b) records the rejected run and the successful unchanged isolated replay.
- The full rerun, independent trace, cost comparison and final evidence review remain open here. Keep the original package and control settings. No release action is authorized.

### 2026-12-28 · P20 development

- The working tree based on `4f96343` adds a frozen release scope, source digest, separate cumulative and stress profiles, readable export, build inspection and independent evidence checks. Preliminary [RUN-020a](evidence.md#run-020a) covers the focused fixtures only.
- Keep external distribution on hold. Use a separate closed-store backup with the matching old binary for rollback. No real accounts or installed app services were used.

### 2026-12-28 · P19 standalone accepted

- **Completed** — P19.1, P19.2, P19.3, P19.T, P19.E (0/3 to 3/3). Added [host capabilities and operator controls](docs/hosts.md), bound the Rust receiver to authenticated channel facts and local authority, and separated the viewer's durable route versions from execution histories.
- **Evidence** — [RUN-019](evidence.md#run-019). Tested the standalone Rust contract with independent stores and synthetic installation identities. The current Go service registry still requires explicit handlers. No physical devices, live links, Kotlin integration, OS-specific runtime guarantees or remote accounts were tested.
- **Recovery** — Disable the affected capability and keep its original target unavailable. Reconcile outstanding work there, reconnect with fresh authority, and review any change of destination explicitly. Separate standalone sessions remain usable.
- **Local commit** — `P19: Fence scoped host operations and preserve independent linked histories`. No push.
- **Next** — P20.1 · Freeze the standalone target and feature matrix, exercise rollback and attach the release evidence review.

### 2026-12-28 · P19 development

- Added host registration, receiver and viewer APIs, flow control, local operator commands and independent authority recovery. [RUN-019a](evidence.md#run-019a) records the focused tests.
- Hold the phase open through regression review. On failure disable the affected service, keep the original destination visible and reconcile at the execution host.

### 2026-12-28 · P18 standalone accepted

- **Completed** — P18.1, P18.2, P18.3, P18.T, P18.E (0/3 to 3/3). Added the [portable Rust service and CLI](docs/portable.md), a stable thread and delivery ledger, per-turn native identities, editable consent, five disclosure modes, session return, interruption recovery and the outbound ACP prompt adapter.
- **Evidence** — [RUN-018](evidence.md#run-018). Native accounts were scripted. ACP v1 does not attest to a portable history cursor. The trusted host supplies independent evidence, including costs, external effects and terminal observations. Real vendor sessions, the app picker and linked devices remain unconfirmed.
- **Recovery** — Freeze the visible thread. Preserve both original histories and their queues. Decline any undelivered proposal, resolve issued work against the original peer and create a separately reviewed destination after native loss.
- **Local commit** — `P18: Preserve native sessions and gate same-thread transfers on reviewed receipts`. No push.
- **Next** — P19.1 · Define explicit host capabilities and ownership before exercising standalone linked-host contracts.

### 2026-12-28 · P18 development

- Implemented schema v11, the Rust service, the operator CLI and the ACP handoff path. Six focused scenarios and the receipt rollback test passed. See [RUN-018a](evidence.md#run-018a).
- The full regression and stress review is still pending at this checkpoint. Keep uncertain attempts with the original peer and do not repeat dispatch.

### 2026-12-28 · P17 standalone accepted

- **Completed** — P17.1, P17.2, P17.3, P17.T, P17.E (0/3 to 3/3). Added the [Agent MCP library and Linux connector](docs/agent-mcp.md), authenticated streams, scoped projection, owner-controlled choices, cancellation, idempotent mutations and per-caller admission limits.
- **Evidence** — [RUN-017](evidence.md#run-017). Only locally controlled callers and scripted provider or native peers were exercised. Same-user OS access is a separate trust boundary. No public listener, remote authorization, live account, app or vendor integration was verified.
- **Recovery** — Revoke the server credential and preserve direct controls. Inspect original effects and the original tree. Use a fresh scoped grant and the same nonce for a missing reply. Never resubmit an uncertain operation under a new identity.
- **Local commit** — `P17: Authenticate scoped MCP delegation and enforce caller budgets`. No push.
- **Next** — P18.1 · Add stable portable threads, binding history, delivery positions and reviewed handoff policies.

### 2026-12-28 · P16 standalone accepted

- **Completed** — P16.1, P16.2, P16.3, P16.T, P16.E (0/3 to 3/3). Implemented the [native Rust service and queue boundary](docs/native-adapters.md) for Codex, Claude Code, OpenCode, Antigravity and DeepSeek Harness. Store v10 protects native IDs and queue ownership across trees. Every delegation still passes through the coordinator.
- **Evidence** — [RUN-016](evidence.md#run-016). All five services were scripted. No vendor executable, app team runtime, Go service or device was contacted. Reported activity is distinct from owned children. The simulated writer fixture verified authorization and effect closure without editing a real project.
- **Recovery** — Withdraw the affected target. Keep direct chats separate. Reattach for observation only with the last acknowledged identity, reconcile unknown effects on the original host, then admit new work only under a reviewed binding.
- **Local commit** — `P16: Preserve native child identities and fence Teams and Jarvis queue ownership`. No push.
- **Next** — P17.1 · Expose the coordinator through a narrow authenticated MCP facade with independent caller grants.

### 2026-12-28 · P15 standalone accepted

- **Completed** — P15.1, P15.2, P15.3, P15.T, P15.E (0/3 to 3/3). Added the optional [ACP client and picker](docs/acp-client.md), local discovery, reviewed launches, host and account scoped history, dynamic options, callback approvals, client text services and the ACP child route.
- **Evidence** — [RUN-015](evidence.md#run-015). Only controlled local agents and adapters were used. Live vendor agents, credentials, installed registry entries, managed Go and Kotlin operation and device behavior remain unconfirmed. A trusted child can act outside the mediated tool and billing limits. No v2 support.
- **Recovery** — Disable the affected profile and keep the original private history. Check external state before recording any resolution. Lost delivery cannot silently launch a replacement, change accounts or repeat work.
- **Local commit** — `P15: Launch reviewed ACP profiles and route scoped external children`. No push.
- **Next** — P16.1 · Add the five native Rust adapter contracts and scripted host events. Keep real native backends with the app.

### 2026-12-28 · P14 standalone accepted

- **Completed** — P14.1, P14.2, P14.3, P14.T, P14.E (0/3 to 3/3). Added the [safe Rust backend](docs/embedded.md), stable identity routing, viewer rotation, durable queue receipts, approved uploads and device calls, retry controls, optional side tasks, media and skill inspection. Audited the app boundary read-only.
- **Evidence** — [RUN-014](evidence.md#run-014). Measured Rust dylibs and simulated hosts only. JNI, actual device grants, Kotlin integration and managed allocations, UI accessibility, updated app settings and real device lifecycle remain deferred. No live service or vendor integration was tested.
- **Recovery** — Disable admission and preserve the original store, queue and owner. Interrupt pending work through the service. Claim on owner replacement, inspect uncertain operations at their original destination and reconcile without replay.
- **Local commit** — `P14: Bind embedded viewers, provider callbacks and device grants to one Rust session`. No push.
- **Next** — P15.1 · Implement the standalone ACP client, reviewed profiles and negotiated child sessions.

### 2026-12-28 · P13 standalone accepted

- **Completed** — P13.1, P13.2, P13.3, P13.T, P13.E (0/3 to 3/3). Finished the [Linux ACP server](docs/acp-agent.md) from checkpoint `d6d2e34`, including editor read and write gates, scoped callbacks, cancellation, exclusive recovery, concurrent admission, bounded replay, protocol ledgers and independent SDK regressions.
- **Evidence** — [RUN-013](evidence.md#run-013). Only synthetic providers and editor fixtures were used. A client terminal acts under its own authority. ACP v1 offers no atomic buffer comparison and replacement. The client must keep volatile requests private. No v2, commercial account, vendor editor, phone runtime or app integration is established.
- **Recovery** — Stop new admissions. Preserve the original root, settings and private store. Inspect the client and upstream receipt, then use `acp-recover` with the reviewed cursor. Disable the service or extension for subsequent sessions. Omit the agent feature to remove the entry point.
- **Local commit** — `P13: Complete scoped ACP v1 editor services and recovery`. No push.
- **Next** — P14.1 · Exercise the standalone embedded Rust boundary and its simulated host. Keep app, Kotlin, Go and device work separate.

### 2026-12-28 · P13 completion work

- Reproduced the unintended refusal, fixed native resolution and checked the editor buffer before replacement. Added use-limit, safety, media, MCP, session, cancellation and lost-response scenarios under `sim/src/p13/`. See [RUN-013c](evidence.md#run-013c).
- The focused checks leave the phase at 0/3 pending final regression and exit review. Keep sessions with uncertain effects in review. Disable editor services and negotiated extensions independently in settings.

### 2026-12-28 · P13 owner-requested partial checkpoint

- **Local checkpoint** — `P13 WIP: Save ACP agent and offline editor checks for handoff`. Recover its ID with `git log -1 --oneline`. This is a pause, with no P13 exit claim. [RUN-013b](evidence.md#run-013b) records the actual checks.
- **Implemented so far** — `acp/src/rpc.rs` and `acp/src/agent/` contain the bounded v1 transport, authentication, sessions, options, streaming, permissions, cancellation, replay, commands and optional services. `cli/src/acp.rs` serves `antigem --acp PRIVATE ROOT SETTINGS` behind feature `acp-agent`. `store/src/editor.{rs,sql}` adds schema v9. Fixtures live in `sim/src/p13/`, `sim/cases/p13.json`, `acp/tests/rpc.rs` and the independent `sim/acp-compat/` workspace.
- **First investigation** — Test a client advertising `fs.readTextFile` with host `services.client_read` enabled. In `acp/src/agent/services.rs` the approved `client_read_file` resolves to `read_file`. In `native/src/workspace/mod.rs`, `resolve_service` requires an inner Ask, while an ordinary local read can return Allow. This is a possible unintended refusal identified by inspection. Reproduce it before changing policy. Preserve the outer one-shot approval, explicit denials, path checks and native rule limits.
- **Remaining** — Exercise and fix editor reads and writes, approval races and changed documents, terminal cleanup, elicitation, image input/output, MCP grants, auth expiry, concurrent sessions, extension denial and slow replay. Check cancellation and lost-response recovery. Review versions and optional capabilities against [the protocol design](docs/10-protocols.md), add separate v1 role ledgers, document the v2 boundary, CLI configuration and examples. The SDK uses a separate lockfile to avoid changing production JSON ordering.
- **Verification** — Build `cargo build -p antigem-cli --features acp-agent --locked --offline`. Run `cargo test -p antigem-acp --all-features --locked --offline` and the SDK commands in RUN-013b. Then run full formatting, checks, strict Clippy, workspace and documentation tests, feature variants, applicable terminal and cross-build regressions, `cargo sim phase P13`, `cargo sim all` and `cargo sim release` including A23/B11. Record real results before marking P13.T or P13.E. Preserve any unresolved effect for review.
- **After acceptance** — Update the existing roadmap, evidence, decisions and this ledger. Commit the P13 completion separately. Continue standalone P14–P20 in sequence. Keep app, Kotlin, Go and actual linked-device changes explicitly deferred. Do not modify the sibling app.

### 2026-12-28 · P13 development checks

- **Work** — Implemented bounded RPC and the agent session and turn paths in `acp/`, the CLI adapter, scoped editor metadata in `store/src/editor.rs` and independent SDK checks in `sim/acp-compat/`. [RUN-013a](evidence.md#run-013a).
- **Pending at this point** — Finish the ACP server’s optional media, MCP and scoped agent operations, test the full editor matrix and record protocol and release evidence. P12 was committed as `3ce50d6`. On a lost response keep unresolved provider effects in review.

### 2026-12-28 · P12 standalone accepted

- **Completed** — P12.1, P12.2, P12.3, P12.T, P12.E (0/3 to 3/3). Added the [standalone delegation console and coding tools](docs/delegation.md), exact model and role selection, an exclusive SQLite v8 tree ledger, scoped events and decisions, child transcripts, per-route and aggregate holds, controlled history and memory, image generation and edits, isolated worktrees, MCP and workflows.
- **Evidence** — [RUN-012](evidence.md#run-012). All model and service responses were synthetic. The simulated worktree had a Git marker. No branch management, automated merge, external agent execution, real provider billing, Kotlin, Go or device behavior was established. An independently authorized stdio process can act outside mediated resource limits.
- **Recovery** — Block automatic work or disable spawning, cancel the affected branch and inspect its original host, session and operation receipts. Resume only a confirmed unsent assignment. Reconcile uncertain delivery with the service, then close the partial report without replay. Export any required transcript before deletion.
- **Local commit** — `P12: Coordinate isolated Rust children with scoped approvals and tree budgets`. No push.
- **Next** — P13.1 · Pin the standard ACP agent schema and map editor sessions, prompts, streaming, permissions, cancellation and replay to the typed engine.

### 2026-12-28 · P12 execution and review

- **Work** — Added the [console and coding controls](docs/delegation.md), child file tools, scoped workflows and MCP, direct media, accounting and the shared memory exercises. See [RUN-012b](evidence.md#run-012b) for the credential-isolation regression and fixes in `native/src/http.rs`, `providers/src/plan.rs` and `agents/src/local/`.
- **Pending at this point** — Verify the final revision with the complete phase and cumulative suites and API 24 build probes. Keep the original tree for review if interrupted. A prior upload does not become safe to repeat on restart.

### 2026-12-28 · P12 development checks

- **Work** — Added the `agents/` routing contract, scoped snapshots, scheduling, settlement, expiry and recovery. `store/src/delegation.rs` persists assignments, progress and financial holds. `engine/src/budget` and `native/src/http.rs` share capacity. [RUN-012a](evidence.md#run-012a).
- **Pending at this point** — Complete direct execution, trusted controls, simulation and release checks for P12. Reconcile uncertain effects in the owning tree before authorizing another assignment. P11 is committed as `620b3a0`.

### 2026-12-28 · P11 standalone accepted

- **Completed** — P11.1, P11.2, P11.3, P11.T, P11.E (0/3 to 3/3). Added the optional [package CLI](docs/packages.md), data-only layout conversion, private archive staging, repository approval, revision locks, schema v7 package storage, skill loading, reviewed declarative hooks and MCP imports. Unknown code and unbound roles remain inactive.
- **Evidence** — [RUN-011](evidence.md#run-011). Only the documented subsets were tested. Remote repository replies, vendor packages and peers were synthetic. No actual marketplace, vendor CLI, install process, browser, app or device was exercised. Imported roles require a separate P12 route.
- **Recovery** — Disable the affected key or quarantine the revision, inspect the prior cached files and roll back offline. Reissue explicit grants after review. Unrelated aliases retain their selections. Restart the coding host to refresh any stale views.
- **Local commit** — `P11: Add scoped package inspection, skill grants and offline rollback`. No push.
- **Next** — P12.1 · Add exact selection, mention and automatic-job rules, account-aware limits and spend reporting.

### 2026-12-28 · P11 development checks

- **Work** — Added `packages/` for data-only parsing, staged local and repository inputs, compatibility reports, marketplace selection, approvals and revisioned access. `store/src/packages.rs` and schema v7 hold package objects, active pointers and grants. [RUN-011a](evidence.md#run-011a).
- **Pending at this point** — Complete activation and layout tests, CLI integration, simulator cases and exit evidence. A cached revision is inactive until the owner's explicit selection and grant. Do not load native roles until P12 routing exists.

### 2026-12-28 · P10 standalone accepted

- **Completed** — P10.1, P10.2, P10.3, P10.T, P10.E (0/3 to 3/3). Implemented [Native, Code and Hybrid modes](docs/workflows.md), an optional restricted Rhai interpreter, structured transformations, bounded workers, per-step gates, protected service forwarding and SQLite v6 workflow receipts. Native remains the default.
- **Evidence** — [RUN-010](evidence.md#run-010). Scripted providers and fixed programs cannot establish real model syntax reliability, cost, service latency or phone performance. The restricted language has no ambient file, network or process API. Workflows require the standalone trusted host. No app or device was changed.
- **Recovery** — Remove the workflow selection or build without the optional interpreter. Inspect the stored steps, reconcile an uncertain operation at its destination and authorize only the remaining work under a new ID.
- **Local commit** — `P10: Add bounded structured and Rhai workflows with per-step receipts`. No push.
- **Next** — P11.1 · Implement reproducible package inspection, safe extraction and revision locking.

### 2026-12-28 · P10 development checks

- **Work** — Implemented `flow/`, borrowed step permissions in `engine/src/steps.rs`, the schema v6 ledger in `store/src/workflow.rs`, host and policy changes, CLI modes and `sim/src/p10/`. Read [RUN-010a](evidence.md#run-010a) for development checks.
- **Pending at this point** — Review the optimized suite, size and startup comparisons, workflow terminal and restart behavior, memory limits and documentation. Use the ledger to inspect an interrupted run. Keep the original operation ID reserved and resolve a potentially applied effect before proceeding.

### 2026-12-27 · P09 standalone accepted

- **Completed** — P09.1, P09.2, P09.3, P09.T, P09.E (0/3 to 3/3). Added an optional [MCP client](docs/mcp-client.md), private HTTP and Linux stdio connections, modern and legacy negotiation, bearer and pre-registered OAuth support, catalog refresh, versioned tool dispatch, resource and prompt grants, portable, eager and client search, and byte-level prefix reports.
- **Evidence** — [RUN-009](evidence.md#run-009). Scripted peers and fixtures only. The supported schema subset, OAuth restrictions, transport scope and disabled callbacks are listed in the client guide. No vendor login, third-party service, real cache behavior, external process sandbox or device result is claimed.
- **Recovery** — Revoke the affected service, then reconnect and review fresh descriptors. For a model with unreliable search, select explicit eager definitions. Reconcile an uncertain effect at the service before any retry.
- **Local commit** — `P09: Add live MCP discovery, scoped transports and prefix inspection`. No push.
- **Next** — P10.1 · Implement separately selectable Native, Code and Hybrid workflow surfaces.

### 2026-12-27 · P09 development checks

- **Work** — Added the optional `mcp` crate, transport policy, Linux program verification, request exposure, Responses client tool search, the CLI connection controls, MCP fixtures and local terminal harness. [RUN-009a](evidence.md#run-009a) records development feedback.
- **Pending at this point** — Finish optimized simulations, cumulative regressions, documentation and exit review before the P09 local commit. If interrupted, check the live checkout and rerun outstanding verifications. No real provider, browser, account or device is required.

### 2026-12-27 · P08 standalone accepted

- **Completed** — P08.1, P08.2, P08.3, P08.T, P08.E (0/3 to 3/3). Implemented [bounded context selection, reviewed memory and /btw](docs/context-cli.md) in the standalone store, tool policy and terminal. Added schema v5 migration, local and reviewed model summaries, opt-in claimable extraction, indexed recall, revision fences and explicit excerpt promotion.
- **Evidence** — [RUN-008](evidence.md#run-008). Estimates use serialized bytes and configured prices. Upstream retention and live service behavior remain unverified. Local forgetting invalidates automatic reuse and keeps transcript retention separate. Host opt-out and tombstones were tested locally. No app sync, device integration or memory migration was performed.
- **Recovery** — Disable extraction, automatic summaries or the side route independently. Use manual selection and retain owner-approved entries. Export via a schema-compatible build before a database rollback.
- **Local commit** — `P08: Add bounded context, scoped memory and volatile side questions`. No push.
- **Next** — P09.1 · Separate MCP catalog, connection state, session exposure and current authorization with a paginated synthetic peer.

### 2026-12-27 · P07 standalone accepted

- **Completed** — P07.1, P07.2, P07.3, P07.T, P07.E (0/3 to 3/3). Implemented [local image import, preview, transforms, masks, generation, editing and independent vision](docs/media.md). Added explicit image-profile selection, one-use consent, protected binary transfers, durable billing records and recovery by provider job ID.
- **Evidence** — [RUN-007](evidence.md#run-007). Only synthetic image data and scripted HTTP peers were used. Provider quality, real billing, remote cancellation and mobile performance remain unconfirmed. Only the documented static PNG and JPEG subset is accepted. Visible pixel content needs manual privacy review.
- **Recovery** — Disable the affected media profile and keep its artifacts and receipts. Poll a supported existing job only after review. Never regenerate an uncertain submission automatically.
- **Local commit** — `P07: Add bounded media tools and recoverable image requests`. No push.
- **Next** — P08.1 · Implement deterministic context selection, approved memory and isolated side requests.

### 2026-12-27 · P07 image operations and interim verification

- **In progress** — Implementations are in `media/`, `store/src/media.rs`, `providers/src/plan.rs`, `native/src/http.rs`, the [CLI media guide](docs/media.md) and `sim/src/p07/`. New commands handle local media, separately approved image tools and job status. See [RUN-007A](evidence.md#run-007a).
- **Remaining** — Verify the final stress, feature selection and cross-build reports. Keep the parent work open until the exit review. Use the same private directory for receipt lookup, and keep images disabled if a route fails.
- **Commit pending** — `P07: Add bounded media tools and recoverable image requests`. No push. P08 follows after this commit.

### 2026-12-27 · P06 standalone accepted

- **Completed** — P06.1, P06.2, P06.3, P06.T, P06.E (0/3 to 3/3). Added an [owner policy](docs/policy-guide.md), dry runs, exact approval and rewrite checks, scoped job control, Git argument validation, workspace locks, private exit receipts and revision-checked checkpoint restoration.
- **Evidence** — [RUN-006](evidence.md#run-006). Linux direct execution was exercised only with the harness-owned helper. Real Git, sandbox enforcement and physical Android remain unverified. A trusted executable can access the account outside mediated checks. Raw shell syntax, PTYs, external hooks and independent network tools remain unavailable on this host.
- **Recovery** — Omit the policy or build without jobs. Retain journals and inspect uncertain exits before doing more work.
- **Local commit** — `P06: Enforce hook policy and supervise approved Linux jobs`. No push.
- **Next** — P07.1 · Add bounded image ingestion, local previews and per-destination vision approval.

### 2026-12-27 · P06 local implementation and interim verification

- **In progress** — P06.1–P06.3 cover `native/src/policy.rs`, `native/src/jobs/`, Linux workspace command and restore paths, `cli/src/policy.rs`, engine consent and audit records, and `sim/src/p06/`. See [the policy guide](docs/policy-guide.md).
- **Evidence** — [RUN-006A](evidence.md#run-006a) records recording-executor checks run before launching any helper and the first lifecycle stress repetitions.
- **Remaining** — Review the cumulative stress result, matched builds and final tests before marking the phase accepted. The first Android probe reported an unused Linux-only method. The declaration is now Linux-scoped.
- **Recovery** — Omit the policy, retain the private journal and inspect unresolved job receipts. Planned local commit `P06: Enforce hook policy and supervise approved Linux jobs`. No push.

### 2026-12-27 · P05 standalone accepted

- **Completed** — P05.1, P05.2, P05.3, P05.4, P05.T, P05.E (0/4 to 4/4). Added a [provider editor and guide](docs/provider-guide.md), scoped authentication, price and recovery settings, seven wire dialects, volatile continuation handling, private inspector retention and a versioned local catalog.
- **Evidence** — [RUN-005](evidence.md#run-005). All provider evidence is simulated. Account onboarding, external subscription flows, actual model quality, production prices, managed OAuth renewal and devices are unconfirmed. Catalog row counts measure metadata. Unsupported API families remain classified in the ledger. The SQLite migration adds catalog and trace tables.
- **Recovery** — Roll back a bad catalog pointer, keep manual profiles, disable the failed adapter and purge private inspection records independently. Never reuse an old credential on a new destination.
- **Local commit** — `P05: Add provider dialects, scoped request editing and offline catalog updates`. No push.
- **Next** — P06.1 · Apply declarative policy and hook rules to a recording executor before enabling supervised jobs.

### 2026-12-27 · P05 implementation and initial checks

- **Implemented** — Provider editing, recovery overrides, seven dialect fixtures, the pinned provider inventory, offline source management, optional trace retention and native auth routes. See the [provider guide](docs/provider-guide.md), `providers/`, `native/src/http.rs`, `store/src/catalog.rs`, `store/src/trace.rs`, `cli/` and `sim/src/p05/`.
- **Evidence** — [RUN-005A](evidence.md#run-005a) covers the development run and a regression found by exercising consecutive Gemini calls. No live accounts involved.
- **Recovery** — Repeat `cargo sim phase P05`, `cargo sim all` and `cargo sim release` on the final code if the optimized run is interrupted. Retain the older catalog if a new source cannot be validated.
- **Pending** — Final optimized verification and exit review for `P05: Add provider dialects, scoped request editing and offline catalog updates`. No push.

### 2026-12-27 · P04 standalone accepted

- **Completed** — P04.1, P04.2, P04.3, P04.T, P04.E (0/3 to 3/3). Added a Rust SQLite store, private range-addressed artifacts, pinned profiles, bounded history, queue receipts, restart reconciliation and [CLI controls](docs/cli.md). Reviewed M1–M6 and froze the [portable v1 envelope](docs/wire-v1.md).
- **Evidence** — [RUN-004](evidence.md#run-004). Linux is the measured runtime. Android evidence is compile-only. No live API, device, app ABI or linked host was exercised. Host limits cover tracked allocations and reservations, with process RSS measured separately.
- **Recovery** — Keep the private store and checkpoint directory, inspect uncertain effects before resolving them and export with a compatible binary before downgrading. Disable native networking independently.
- **Local commit** — `P04: Persist recoverable sessions and bound long-chat memory`. No push.
- **Next** — P05.1 · Extend the profile editor and recovery overrides, then expand the offline provider matrix.

### 2026-12-27 · P04 implementation and initial measurements

- **In progress** — Work is present for P04.1–P04.3. See `store/`, `engine/src/budget/`, the [CLI guide](docs/cli.md), [wire envelope](docs/wire-v1.md), `sim/src/p04/` and `sim/android-probe.sh`. Keep the parent checkboxes open until final validation.
- **Evidence** — [RUN-004A](evidence.md#run-004a). The preliminary 15-process comparison passed after correcting a missing artifact in the copied fixture. Retained-page accounting and queue identity checks were tightened after that measurement.
- **Recovery** — Preserve the existing database and journal separately from the project. Repeat the P04 phase check and release comparison with the latest code. A benchmark helper must use a fresh isolated copy, including the artifact.
- **Commit pending** — `P04: Persist recoverable sessions and bound long-chat memory`. No push. Complete final tests, documentation and review first.

### 2026-12-27 · P03 standalone accepted

- **Completed** — P03.1, P03.2, P03.3, P03.T, P03.E (0/3 to 3/3). Added a Linux workspace adapter, bounded file tools, exact diff approval and a private preimage and result journal. The CLI now supports [coding turns](docs/cli.md#review-a-coding-turn-on-linux).
- **Evidence** — [RUN-003](evidence.md#run-003). Linux local files only. No guarantee against a malicious process running under the same identity or unseen unsaved buffers. Full restart, pooled budgeting and long-history measurements belong to P04.
- **Recovery** — Omit the private directory to keep edits disabled. Preserve journal files for reconciliation and never repeat an uncertain change.
- **Local commit** — `P03: Guard Linux workspace reads and journal approved patches`. No push.
- **Next** — P04.1 · Add Rust SQLite sessions, bounded artifacts and the D07 shared memory controls.

### 2026-12-27 · P00 design addendum · Long-chat memory

- **Completed** — Recorded D07, Balanced defaults, per-resource controls, eviction behavior and measurement criteria. Phase counts remain 3/21 and numbered steps 10/66. No implementation checkbox changed.
- **Evidence** — [DESIGN-002](evidence.md#design-002). Reviewed against the P01–P02 source and existing budgets. No executable tests or benchmarks apply to this documentation change. A23 and B11 are planned.
- **Recovery** — If a target cannot meet the proposed values, keep data and permission guarantees intact. Record measured peaks and adjust the affected preset with evidence.
- **Local commit** — `P00: Define balanced long-chat memory budgets and stress criteria`. No push.
- **Next** — Continue the active standalone phase. Collect file output within bounds at P03.2 and implement the shared host policy at P04.1.

### 2026-12-27 · P02 standalone accepted

- **Completed** — P02.1, P02.2, P02.3, P02.T, P02.E (0/3 to 3/3). Added the profile editor, portable request plan and decoder, destination-scoped bearer injection, single-attempt native client and interactive controls. CLI instructions are in [the guide](docs/cli.md).
- **Evidence** — [RUN-002](evidence.md#run-002). Simulations establish local behavior only. No vendor acceptance, live TLS, credential refresh service or billing was tested. This bearer route has no provider-specific safe replay agreement. The first file effects remain synthetic.
- **Recovery** — Build the CLI without default features to disable network dispatch and retain offline inspection.
- **Local commit** — `P02: Add Chat Completions previews, streaming and bounded recovery`. No push.
- **Next** — P03.1 · Bind a project root, protect sensitive paths and persist effect intent before writes.

### 2026-12-27 · P01 standalone accepted

- **Completed** — P01.1, P01.2, P01.3, P01.T, P01.E (0/3 to 3/3). The workspace now includes the v1 wire contract, serialized session engine, bounded in-memory history, replay CLI and separate development simulator.
- **Evidence** — [RUN-001](evidence.md#run-001). P01 uses volatile receipts and simulated tools. Durable queue release, wire compatibility and device performance remain unverified.
- **Recovery** — Use the passive replay CLI. It cannot run a tool or contact a service.
- **Local commit** — `P01: Build portable session contracts and deterministic offline replay`. No push.
- **Next** — P02.1 · Add profile revisions, outbound filtering and a frozen Chat Completions preview.

### 2026-12-27 · P00 accepted · Architecture and first milestone

- **Completed** — P00.1, P00.2, P00.4 and P00.E close the phase. P00 moved from 1/4 to 4/4. P00.3 and P00.T remain the design fixture and offline plan.
- **Owner decisions** — Desktop CLI first, all modes phased in, Rust engine with Kotlin device services and Go-managed linked operations, OpenAI-compatible Chat Completions first, Rust-owned SQLite, project reads allowed and permission required for edits, commands and external transfers.
- **Evidence** — [REVIEW-001](evidence.md#review-001) records the P00 design review. No executable tests apply to this phase. Hardware and live compatibility evidence remain outstanding for later phases.
- **Recovery** — If a later measurement contradicts an adapter choice, keep the public contract and record the affected target and decision before revising that adapter.
- **Local commit** — `P00: Establish AntiGem Agent architecture and offline test plan`. No push.
- **Next** — P01.1 when requested. No implementation step has started.

### 2026-12-27 · P00.1 partial · License and phase workflow

- **Completed** — Applied [GPL-3.0-or-later](README.md#license) and recorded D06. Added the standing [one local commit per completed phase](AGENTS.md#local-phase-commits) rule. Expanded the [API recovery design](docs/15-api-recovery.md) and its future tests.
- **Remaining** — P00.1 still needs platform, host and initial provider decisions. P00.2 and P00.4 remain open. Counts are unchanged. Provider behavior is planned only.
- **Verification and commit** — Documentation and license changes only. No executable tests ran. P00 remains incomplete, so no phase commit or push was made.
- **Next** — Resume P00.1. Preserve this license decision and include the planning baseline in the eventual P00 commit once its requirements are met.

### 2026-12-27 · P00 · Planning baseline

- **Completed** — P00.3 adopts the synthetic first-turn fixture. P00.T defines the isolated workspace, scripted decisions, deterministic time and expected outcomes. See [DESIGN-001](evidence.md#design-001).
- **Open** — P00.1 host and platform choices, P00.2 architecture decisions and P00.4 measured baseline plan. The first milestone still needs a target. GPL-3.0-or-later is a recommendation only.
- **Verification** — Documents only. No compilation, tests, installs, provider calls or performance measurements.
- **Next** — Resume at P00.1. Once the necessary decisions are settled, P01 starts with a minimal replayable core.

### Template for the next handoff

Copy this structure above the latest entry and replace the prompts.

- **Date, phase, step IDs and target** — Include the build or feature scope where relevant.
- **Completed** — Describe the observable change and link the relevant files. Include counts before and after.
- **Partial or blocked** — State what remains, why and what would unblock it.
- **Evidence** — Link the [record](evidence.md) or state exactly what was not checked.
- **Recovery** — Give the smallest safe rollback or continuation if interrupted.
- **Local commit** — Record the phase commit subject or why the commit is pending. Report the resulting ID to the user after success. Never push.
- **Next** — Name the next open step and the first concrete action.
