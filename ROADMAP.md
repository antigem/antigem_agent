# Build order

[Progress and handoff](progress.md) · [Overview](README.md) · [Architecture decisions](DECISIONS.md) · [Offline testing](docs/14-offline-testing.md) · [Acceptance cases](docs/12-acceptance.md)

Build the Rust coding agent first. Use a small CLI to exercise the engine before implementing a polished terminal interface. Prove the Android boundary and budget early. Keep the larger app integration, cross-agent switching and universal ACP coverage separable. Use the numbered checkboxes here as the source of step completion. Update the [phase totals](progress.md) and [evidence log](evidence.md) as work changes. Each phase has a separate offline check and exit review.

## Delivery milestones

| Milestone | Phases | User-visible result |
| --- | --- | --- |
| First safe coding turn | P00–P04 | Choose one API, inspect a send, read/search, review a patch and recover a chat in the CLI. |
| Practical API agent | P05–P08 | Broad profiles and provider families, safer command execution, hooks, images, memory and /btw. |
| Extensible Rust agent | P09–P12 | Live MCP, optional workflows, package import, exact model routing and Rust API children. |
| First-party integration | P13–P14 | External editors can use the agent. AntiGem can embed the same core and reuse its native services. |
| Interoperable agents | P15–P18 | Standalone ACP client, app-native delegation, MCP delegation and portable switching. |
| Target-specific release | P19–P20 | Authorized linked execution where supported, measured compatibility and release evidence per target. |

The first scope is the Rust repository. P14 and the app portions of later phases describe future work in the app. The project can ship a useful CLI without completing them. No account calls, app edits, builds, installs or live benchmarks are authorized by the plan alone.

**Each completed phase gets its own local commit.** Follow the [owner's standing commit instructions](AGENTS.md#local-phase-commits) after every exit review. Once all work is done and every required test passes, the AI must commit that phase locally before starting the next. Keep a partial or failing phase uncommitted. Never push. The user handles remote publication.

## Testing from the first phase

**The required automated suite must run without API keys, internet access, installed agent CLIs or model downloads.** Prepare the Rust toolchain and locked dependencies separately. Build the simulator alongside the engine in P01 and expand it in each phase. Exercise production behavior against synthetic peers and disposable data. Keep the simulator out of release builds.

The [offline testing guide](docs/14-offline-testing.md) defines the proposed one-command workflow, scenario format, failure injection and evidence rules. Every phase below owns an offline check. Include its positive and negative cases in the cumulative suite as soon as the corresponding feature exists. Keep real provider, model-quality, external CLI and physical device evidence separate. Missing accounts never block the offline path.

## Dependencies

**Long-chat memory requirement** — Follow [the memory budget](docs/16-memory-budget.md) across all subsequent phases. P03 keeps result bodies bounded. P04 introduces the shared allocation budget, spill-to-disk, settings and measured history-size comparison. Every later producer must use that same budget. Include [A23 and B11](examples/long-chat.md) for each applicable surface. Do not multiply the process budget by the number of chats or children.

```mermaid
flowchart LR
    A[P00 Decisions] --> B[P01 Contracts]
    B --> C[P02 First API and preview]
    C --> D[P03 Safe file turn]
    D --> E[P04 Durable CLI and phone feasibility]
    E --> F[P05 Providers]
    E --> G[P06 Hooks and shell]
    F --> H[P07 Images]
    F --> I[P08 Memory and side questions]
    F --> J[P09 MCP and cache]
    G --> J
    J --> K[P10 Optional workflows]
    J --> L[P11 Packages]
    F --> M[P12 Rust children]
    G --> M
    E --> N[P13 ACP agent]
    E --> O[P14 App backend]
    M --> P[P15 ACP client]
    M --> Q[P16 Native adapters]
    O --> Q
    M --> R[P17 Agent MCP]
    Q -. native targets .-> R
    J --> R
    M --> S[P18 Portable timeline]
    Q -. native targets .-> S
    I --> S
    P --> T[P19 Linked hosts]
    Q --> T
    T -. linked release .-> U[P20 Release evidence per target]
    E -. CLI release .-> U
    O -. app release .-> U
```

Arrows denote core prerequisites. An optional branch can be deferred with its feature unavailable. P13 and P14 can be prototyped after P04 using the same stable boundary. P15 can be delivered independently of the app. P20 is a gate for **each** released target, including the small CLI before linked-host work. Feature-specific dependencies below take precedence over diagram shortcuts.

## Milestone 1 • useful and recoverable

<a id="p00"></a>

### P00 · Decide boundaries before code

**Read** [decisions](DECISIONS.md), [architecture](docs/01-core.md) and [integration map](docs/11-integration.md).

- [x] **P00.1** Record the [owner's choices](DECISIONS.md#accepted-p00-decisions) for first host, platforms, modes, engine ownership, storage, initial API and default permissions. Record the license and initial toolchain targets. Verify actual toolchain support before distribution.
- [x] **P00.2** Define [implementation boundaries](DECISIONS.md#implementation-boundaries) for identity, secrets, storage authority, tool isolation, transport, event schema, protocol versions and optional dependencies. Keep provisional choices reversible.
- [x] **P00.3** Adopt the [first coding turn](examples/first-turn.md) as the starting fixture, including two tiny files, deterministic provider transcripts and expected failure points.
- [x] **P00.4** Choose [comparison baselines](docs/12-acceptance.md#p00-baseline) and record missing devices. Define which extras can be compiled out and which must work on ARM32.

- [x] **P00.T · Offline test design** — Specify a synthetic workspace, protected canary, scripted approval, deterministic clocks and expected effects. Mark any dependency on personal files, vendor accounts or external network as a design defect in the required suite.

- [x] **P00.E · Exit review** — [REVIEW-001](evidence.md#review-001) identifies the owner of a request, file edit, approval, credential, session and remote operation. The first goal is limited to one safe coding turn. Keep undecided adapters behind ports.

<a id="p01"></a>

### P01 · Workspace and deterministic engine

**After P00**. Create the Cargo workspace only in this later coding phase. Start with contract, engine and CLI modules. Keep platform and provider crates optional.

- [x] **P01.1** Create the minimal Cargo workspace with `GPL-3.0-or-later` package metadata. Define typed IDs, stable wire enums, version negotiation, command receipts, cancellation and error categories. Include history paging, artifact references, child ownership and host capabilities as contracts.
- [x] **P01.2** Implement a serialized session loop, bounded event channel, synthetic clock, replay transport, in-memory store and deny-by-default tools. Make a fake question, approval and cancellation observable without UI.
- [x] **P01.3** Define the Android-compatible command envelopes now. No terminal state, Tokio handle or filesystem path crosses into the public contract.

- [x] **P01.T · Offline check** — Build the test-only scenario runner. Exercise success, duplicate send, interruption and slow consumption in memory. Prove an unexpected request fails the case and the same seed reproduces the same event order.

- [x] **P01.E · Exit review** — Replay one completed and one interrupted turn. Duplicate commands return the same receipt. Order is stable with a slow consumer. Start A01 and B01. **Recovery**. Keep a deterministic replay-only binary until real dispatch is ready.

<a id="p02"></a>

### P02 · First provider codec and exact preview

**After P01**. Read [control](docs/02-control.md), [providers](docs/03-providers.md) and [API recovery](docs/15-api-recovery.md).

- [x] **P02.1** Implement profile revisions, the blank and coding prompt paths, per-source toggles, basic context estimates, redaction, a destination-bound credential port, request manifest and immutable preview.
- [x] **P02.2** Add the OpenAI-compatible Chat Completions codec, SSE decoder, non-stream response, bounded client, usage and error normalization. Implement staged timeouts, retry count and error-class controls, cancellation, backoff, server cooldowns and delivery checks. Keep one owner for all attempts. Never automatically replay an uncertain paid operation without a valid provider guarantee.
- [x] **P02.3** Add CLI actions for selecting a profile, editing timeout and retry settings, previewing effective limits, inspecting the next send, continuing, stopping and reporting usage. Show slow progress, countdown, wait longer and disable remaining retries. Use a safe credential prompt or host reference. Start with replay fixtures. A real send requires explicit access and spending authority.

- [x] **P02.T · Offline check** — Use the production serializer and stream parser against an in-process HTTP peer. Check exact sanitized request, fragmented UTF-8 and tool calls, non-stream replies and the [P02 timeout and retry scenarios](examples/offline-scenarios.md#api-recovery). Assert exact send counts and virtual delays, including zero retries.

- [x] **P02.E · Exit review** — Blank mode sends the minimum envelope. Handle invalid frames, 401, rate limit, slow responses, deadline exhaustion and disconnect safely. A02–A04, A07 and A22 for this surface. **Recovery**. Disable network dispatch independently of history and replay.

<a id="p03"></a>

### P03 · Safe project reads and one reviewable edit

**After P02**. Implement the non-optional [policy path](docs/06-safety.md) before enabling real effects. Use the [coding workflow](docs/13-coding.md) for project selection, revision checks and patch review.

- [x] **P03.1** Resolve one explicit workspace root, path rules, protected content filters, file versions, synthetic approval UI and durable effect intent. Use a minimal persistent journal before enabling writes.
- [x] **P03.2** Add file list, text search, range read, user question and version-checked patch with a diff and checkpoint. Limit result bytes during collection, validate all tool arguments and preserve call IDs. Use bounded readers and previews, with explicit overflow handling before the P04 artifact store exists.
- [x] **P03.3** Execute one native tool iteration at a time. Show results and support denial or cancellation. No shell, external endpoints beyond the chosen model, automatic installs or plugin runner.

- [x] **P03.T · Offline check** — Run the first-turn script against a disposable filesystem. Require one exact approved change. Repeat with denial, a changed file and a forbidden read. Inspect the final files independently of the tool's reported success.

- [x] **P03.E · Exit review** — The user can inspect and reject an exact diff, accept a separate one and see the resulting state. Refuse symlink escapes, late replies and a conflicting edit. A05–A07 and file subset of A17. **Recovery**. Keep read-only mode when journal or filesystem guarantees are missing.

<a id="p04"></a>

### P04 · A usable CLI and an early Android decision

**After P03**. Finish the [durability design](docs/01-core.md). This is the first internal milestone.

- [x] **P04.1** Implement stable sessions, Rust-owned SQLite and migrations, streaming snapshots, crash states, artifact lifecycle, reattach, pagination, queue acceptance and one-owner reconciliation. Add list, resume, fork, inspect, delete and export controls. Complete the [memory budget checklist](docs/16-memory-budget.md#p04-checklist) for implemented features before accepting this step.
- [x] **P04.2** Complete the demo from a fresh profile through a patch and a restart. Simulate failure immediately after the write and after request dispatch. Preserve retry counts, confirmed receipts, cooldowns and remaining time across restarts. Require explicit recovery for unknown outcomes.
- [x] **P04.3** With separate authorization, measure the minimal dependency graph and Android cross-target feasibility. Prototype batched event transport and a host service mock. Compare portable versus platform-provided networking and measure Rust-owned SQLite on each available target. No production app UI required.

- [x] **P04.T · Offline check** — Reopen a private SQLite store at every dispatch and edit boundary. Inject disk exhaustion, a crash, a stale viewer and a missing receipt. Confirm a single accepted turn and no automatic duplicate effect. Add the A22 restart case. Run B10 and the [A23 and B11 memory scenarios](examples/long-chat.md) alongside the normal history workload.

- [x] **P04.E · Exit review** — A01, A02, A17, A22–A23, B01–B03 and B10–B11 have evidence for the first host. Record real process peak and retained memory versus history length. Record ARM evidence gaps. Freeze the first compatible event envelope. **Recovery**. Drop optional dependencies or change host adapters before exposing a stable public API.

## Milestone 2 • practical customization

<a id="p05"></a>

### P05 · Provider and configuration breadth

**After P04**. Follow the [coverage ledger](research/providers.md). This is an ongoing coverage program with a finite initial gate.

- [x] **P05.1** Implement the full request editor, typed overlays, account separation, capability inspection, manual model IDs, route-specific costs and redacted request/response comparison. Add [recovery presets and overrides](docs/15-api-recovery.md) per account, model, operation, profile and invocation, with an effective policy preview.
- [x] **P05.2** Add Responses, Messages and Gemini codecs one at a time with capture/replay fixtures. Preserve opaque continuation data only where compatible. Complete usage, cancellation, partial call and error matrices per dialect.
- [x] **P05.3** Add the lean provider index, lazy model shards, offline discovery, source updates, rollback and exception registry. Account for every listed ID as supported, partial, blocked or pending. Track OpenCode plugin-only sources independently.
- [x] **P05.4** Expand to cloud auth, custom schemas and specialized APIs. The [missing-route breakdown](research/providers.md#what-the-first-four-codecs-would-miss) suggests prioritizing Bedrock next. Never hold the first CLI release for all live accounts. Never market catalog presence as working compatibility.

- [x] **P05.T · Offline check** — Replay independent request and response examples for each codec. Apply [catalog and custom-route cases](docs/14-offline-testing.md#provider-matrix) to every pinned ID. Repeat A22 across supported routes and verify override precedence and retry classifications. Report missing protocol coverage separately from catalog parsing. No online discovery or credentials.

- [x] **P05.E · Exit review** — All four core dialects have fixtures, supported routes have explicit evidence, every catalog row has a disposition and custom URLs cannot inherit stale credentials. A02–A04, A19, A21, A22 and B04. **Recovery**. Pin the previous catalog and disable only a failing adapter.

<a id="p06"></a>

### P06 · Hooks, commands and jobs

**After P04**. Implement [policy composition](docs/06-safety.md).

- [x] **P06.1** Add the permission simulator, declarative hooks, argument rewrites, approval expiry and audit trail. Test all failures with a fake executor before any production shell support.
- [x] **P06.2** Introduce direct executable operations, environment grants, job supervision and explicit sandbox capability detection on the selected host. Gate shell syntax, external hooks, network tools and PTYs separately.
- [x] **P06.3** Add guarded Git actions, workspace conflicts, checkpoints, scoped output retrieval and independently cancellable jobs. Keep a usable native-only tool set.

- [x] **P06.T · Offline check** — Send dangerous and rewritten inputs to a recording executor. Require zero dispatches for denied actions. Exercise a benign harness-owned job for cancellation and capture. Check synthetic secrets split across chunks, previews, logs and exports.

- [x] **P06.E · Exit review** — A05–A07, A17, A21 and B09. Unknown effects cannot bypass review through an allowed prefix or hook. **Recovery**. Disable opaque execution and keep direct workspace tools.

<a id="p07"></a>

### P07 · Built-in image support

**After P05**. Follow [image operations](docs/05-tools.md).

- [x] **P07.1** Add bounded artifact ingestion, input capability checks, local preview, vision disclosure, thumbnail and file picker adapters.
- [x] **P07.2** Implement one image-generation route, one edit path, mask validation, per-image model selection, progress and cost receipts. Include a hosted provider tool only with enforceable preauthorization.
- [x] **P07.3** Add alternate media routes incrementally. Keep text-only models usable with a separate image profile.

- [x] **P07.T · Offline check** — Feed tiny image fixtures, edit masks, partial previews, corrupt data and fake billed receipts through the real media path. Verify model selection, upload consent, artifact limits, cleanup and no double billing in the simulated ledger. Run the A22 interrupted-job case.

- [x] **P07.E · Exit review** — A14, A22 and B07, including cancellation after billing, oversized input and no unintended transfer. **Recovery**. Preserve generated artifacts and disable the affected model action.

<a id="p08"></a>

### P08 · Memory, context and /btw

**After P05**. Use [memory and side questions](docs/07-memory.md).

- [x] **P08.1** Add deterministically selected context, call-group preservation, source budgets, manual compaction and explicit summary controls. Read bounded ranges for context and summaries. Repeat A23/B11 with retrieval, compaction and side questions.
- [x] **P08.2** Implement structured memory proposals, approve, correct, expire, delete, retrieve and export. Add background extraction only after consent, budget and privacy controls are available.
- [x] **P08.3** Implement volatile side requests, independent cancellation and optional explicit promotion. Test main state isolation before adding alternate providers.

- [x] **P08.T · Offline check** — Have a scripted model propose, recall, correct and forget a memory. Compare paired runs with and without /btw during approval. Check storage and the next outbound request for leaked side content. Replay oversized histories and compaction.

- [x] **P08.E · Exit review** — A09, A10, A21 and long-history B03. No paid helper runs when disabled. **Recovery**. Retain manual context and user-approved memories, disable the problematic background or side feature.

## Milestone 3 • extensions and children

<a id="p09"></a>

### P09 · MCP and live discovery

**After P05 and P06**. Implement [MCP and prefix management](docs/04-mcp-cache.md).

- [x] **P09.1** Separate catalog data, transport readiness, session exposure and current authorization. Start with a deterministic fake server. Add approved stdio and HTTP transports with revision-specific negotiation, auth and resource limits.
- [x] **P09.2** Implement eager and on-demand discovery, search, description and versioned invocation. Add live notification handling, refresh coalescing, resource and prompt grants, reconnect and stale-state handling.
- [x] **P09.3** Compare stable portable discovery to native search and eager schemas. Surface the first changed prefix segment and reported cache usage.

- [x] **P09.T · Offline check** — Connect fake paginated MCP peers. Add Notes and revoke Deploy mid-stream. Delay an old refresh, disconnect and reconnect. Compare actual outgoing prefix bytes and verify the old call cannot run. Label simulated cache counters explicitly.

- [x] **P09.E · Exit review** — A08 and B04–B05. Revocation during streaming prevents dispatch. Disconnected tools cannot fake availability. **Recovery**. Disable the affected connection or revert its exposure to explicit user-selected schemas.

<a id="p10"></a>

### P10 · Optional Code and Hybrid modes

**After P09**. Implement [workflow limits](docs/05-tools.md).

- [x] **P10.1** Prototype a restricted embedded Rhai engine and a small structured alternative against a shared corpus. Start with read-only, bounded workflows and a synthetic tool registry.
- [x] **P10.2** Add execution limits, cancellation, step receipts, typed transformations and bounded parallelism. Gate writes on ordinary per-step authorization. Keep schema and examples short.
- [x] **P10.3** Measure output correctness, invalid syntax, startup, binary growth, data movement, cost and retries. Keep Native as the fallback where actual model reliability is unknown.

- [x] **P10.T · Offline check** — Replay fixed Native, Code and Hybrid call plans over the same data. Compare results, model requests and side effects. Inject bad syntax, recursion, limit exhaustion and a denied step after a successful write.

- [x] **P10.E · Exit review** — A05, A20 and B06. No bypass or duplicate side effect. **Recovery**. Native mode remains usable with the interpreter compiled out.

<a id="p11"></a>

### P11 · Package discovery and compatibility

**After P09** for MCP activation. Markdown-only discovery can begin after P06.

- [x] **P11.1** Implement [package inspection](docs/09-extensions.md), input grammar, immutable provenance, safe extraction, revision locking, component report and atomic rollback.
- [x] **P11.2** Support Agent Skills and portable declarations first. Add Claude marketplace and plugin layouts, Antigravity, Codex and data-only imports for other agents. Keep unknown executable components disabled.
- [x] **P11.3** Add update diff, selected-component enablement, trust changes, offline rollback and schema migration. Any imported role requiring P12 stays inactive until routing exists.

- [x] **P11.T · Offline check** — Use local synthetic repositories, archives and marketplace replies for each supported layout. Inspect a pasted command, reject unsafe content and roll back a failed update. Assert no installer, hook or external network request ran during inspection.

- [x] **P11.E · Exit review** — A13, A05, A07 and metadata part of B04. A pasted command cannot execute. **Recovery**. Quarantine the affected revision and preserve unrelated trusted packages.

<a id="p12"></a>

### P12 · Rust children and coordinator contract

**After P05 and P06**. Follow [model selection](docs/08-agents.md).

- [x] **P12.1** Add exact target selection, mentions, always-ask and eligible pool rules. Include a global kill switch for automatic model jobs and disclose spend by category.
- [x] **P12.2** Implement task-only delegation, direct in-process Rust child sessions, event subscription, wait, report, approval routing, cancellation and conflict detection. Share transport pools and immutable data only within compatible scopes. Reserve child memory from the same process budget and repeat A23/B11 under concurrency.
- [x] **P12.3** Add lineage, tree-wide reservations, concurrency, limits, partial recovery, optional worktrees and capability projection. Add snapshot context and memory after P08. Add direct image routing after P07.

- [x] **P12.T · Offline check** — Script a pinned reviewer, selectable explorer and unavailable role. Race two children for the remaining budget, cancel a branch and reject cycles. Check A22 shared cooldowns and retry reservations with unrelated accounts. In stress mode queue 100 simulated children while enforcing the configured active limit.

- [x] **P12.E · Exit review** — A11, A22 and B08. Model choice is explainable and deterministic. Parent work continues without polling calls. **Recovery**. Disable spawning and keep active child status visible until reconciled.

## Milestone 4 • interfaces and app

<a id="p13"></a>

### P13 · Serve AntiGem Agent over ACP

**Standalone Linux scope accepted.** [Agent guide](docs/acp-agent.md) · [Evidence](evidence.md#run-013)

**After P04** for minimal sessions. Implement [ACP agent role](docs/10-protocols.md) independently of consuming other agents.

- [x] **P13.1** Pin v1 schema and roles. Map session creation, prompts, cancellation, permissions, streaming, errors and replay to the same typed engine. Implement optional capabilities only as backing features become ready.
- [x] **P13.2** Add standard model/config controls, commands, media and client services. First demonstrate a generic client works with no private extensions.
- [x] **P13.3** Add negotiated inspector, side-question and agent-control extensions where needed. Gate v2 separately. Keep auth and standard fallbacks intact.

- [x] **P13.T · Offline check** — Drive the real Rust ACP agent with a scripted editor over protocol frames. Cover standard-only and extension-aware clients, history replay, rejected permissions, unsupported extensions, cancellation and late updates.

- [x] **P13.E · Exit review** — A15 with minimal and extended clients. Lacking an optional extension cannot block standard use. **Recovery**. Disable the affected capability or extension without changing the CLI.

<a id="p14"></a>

### P14 · Embedded AntiGem backend

**Standalone scope after P04.** The numbered boxes track the Rust side of the following requirements, including the [host audit](docs/embedded.md) and simulated lifecycle. The app requirements stay open independently under the [integration map](docs/11-integration.md).

- [ ] **App follow-up** — Kotlin backend and screens, JNI, real content providers and vault, combined managed and native allocations, accessibility, search and guide generation, migration and physical phone workloads. Preserve existing identities. No app edits in this scope.

- [x] **P14.1** Exercise batched native operations and cancellation under rotation, background, memory pressure, vault lock and process death. Measure the minimum Android library before enabling additional features. Expose the same memory controls, propagate host pressure and repeat A23/B11 including native and managed allocations.
- [x] **P14.2** Introduce a feature-gated agent identity, thin backend, queue receipts, paging, artifact rendering, approval and host settings. Adapt profiles, instruction sources, memory, skill inspection and in-process tools as each becomes ready. Expose [Timeouts and retries](docs/15-api-recovery.md) using the CLI policy schema, with an active countdown, stop and one-time extension in chat.
- [x] **P14.3** Audit old chat restore, Local isolation, caller history, project targeting, setup flows, Settings search, guide generation and accessibility. Keep existing agents selectable when the library is unavailable.

- [x] **P14.T · Offline check** — Replay the shared event corpus through a simulated host and, when available, the Kotlin adapter. Exercise rotation, duplicate queue delivery, revoked URI, locked vault, missing native library and reconnect. Run A22 reattachment and one-time overrides. Keep real JNI and device evidence separately pending.

- [x] **P14.E · Exit review** — A01, A09, A10, A14, A17, A18, A22 and phone B01–B03, B07 and B09 for enabled features. **Recovery**. Disable admission to the new backend. Preserve its conversations and original ownership.

## Milestone 5 • cross-agent workflows

<a id="p15"></a>

### P15 · Standalone ACP client and app profiles

**After P12** for delegation. App client UI requires P14 or an equivalent shared interface. Reuse fixtures from P13. Numbered steps cover the [standalone Rust picker](docs/acp-client.md).

- [ ] **App follow-up** — Integrate the picker, account and service controls through the existing managed process owner. Verify the app can run an ACP session without a Rust parent model.

- [x] **P15.1** Choose the host’s client owner. Add registry discovery, manual profile configuration, reviewed launch and capability negotiation. Keep discovery separate from installation.
- [x] **P15.2** Implement independent picker sessions, dynamic options, approved server selection and external child execution. Track advertised, mounted and authorized capabilities separately.
- [x] **P15.3** Add absent-capability and cancellation tests, representative agent and adapter fixtures and a per-version protocol ledger.

- [x] **P15.T · Offline check** — Reverse P13's roles. Connect the production ACP client to scripted agents with different versions, capabilities, prompts and resume support. Verify unrelated agent profiles stay usable after a simulated peer dies.

- [x] **P15.E · Exit review** — A15 and A11, including standalone Rust using an ACP child, and later an app ACP session with the Rust model loop unloaded. **Recovery**. Disable the offending profile only.

<a id="p16"></a>

### P16 · Reuse existing AntiGem agents

**After P12 and P14.** The numbered scope covers the [Rust adapter contracts](docs/native-adapters.md) and synthetic native peers.

- [ ] **App follow-up** — Bind each live service, Teams and Jarvis through the existing app machinery. Confirm actual provider IDs, approvals, spend, interruption and reattachment on each device. No generic ACP conversion required.

- [x] **P16.1** Adapt the existing native session machinery for Codex, Claude Code, OpenCode, Antigravity and DeepSeek Harness. Preserve account and native ID mappings, approvals and cancellation semantics.
- [x] **P16.2** Support a focused request, report, interrupt and reattach for each adapter that can provide it. Mark unsupported actions explicitly. Keep provider-managed child activity distinct from owned runs.
- [x] **P16.3** Expose the coordinator to Teams and Jarvis without a running Rust parent. Check permission inheritance and prevent duplicate queue consumers.

- [x] **P16.T · Offline check** — Exercise the five native adapter contracts with synthetic backend events, including ID changes, approval, detach and unsupported resume. Require zero ACP calls for native targets and zero parent model calls for manual selection.

- [x] **P16.E · Exit review** — A11, A17 and B08 with each enabled native backend. **Recovery**. Disable delegation for a backend while preserving normal direct chat.

<a id="p17"></a>

### P17 · Agent MCP server

**After P09 and P12** for Rust-only clients. The [standalone service](docs/agent-mcp.md) uses the P15 and P16 executor contracts.

- [ ] **App follow-up** — Register live app targets with the managed service owner. Verify actual CLI credentials, process isolation and linked-device authorization separately.

- [x] **P17.1** Authenticate callers and bind scopes, register coordinator actions as MCP tools, limit exposed roles, implement wait and restricted result retrieval.
- [x] **P17.2** Preserve parent identity, idempotency IDs, cancellation and aggregate budgets. Deny recursive loops, unbound actors and privilege expansion.
- [x] **P17.3** Compare the direct Rust path with external MCP calls to equivalent synthetic tasks. The policy decision and recorded effect must agree.

- [x] **P17.T · Offline check** — Use two isolated MCP callers. Drop a spawn response and retry the same ID. Require one child, no cross-caller access and no recursive delegation. Compare direct and MCP result permissions.

- [x] **P17.E · Exit review** — A05, A11, A16 and B08. Another compatible agent can delegate with no Rust parent model request. **Recovery**. Revoke the server session and retain independently authorized direct calls.

<a id="p18"></a>

### P18 · Portable conversations

**After P08 and P12** for Rust profiles. The [standalone service and CLI](docs/portable.md) use offline native peers and the local ACP client. See [evidence](evidence.md#run-018).

- [ ] **App follow-up** — Connect the Kotlin picker and existing native backends and validate real peer receipts on each supported host.

- [x] **P18.1** Add stable visible thread IDs, native binding history, per-turn attribution, delivery cursors, omitted ranges and transition policies.
- [x] **P18.2** Implement model change, reuse, restart/resume, new session with handoff and refusal. Preview all disclosure. Protect queued work and ongoing effects. No automatic quota handoff.
- [x] **P18.3** Add summary-only, selected, full eligible and fresh transfers. Store original records separately. Demonstrate return to a previous native session and failure to resume.

- [x] **P18.T · Offline check** — Replay [quota exhaustion and a round trip between agents](examples/offline-scenarios.md#handoff-round-trip) with resumable and lost sessions. Confirm only allowed gaps transfer, pending work keeps its original owner and the exhausted provider is never asked for a summary.

- [x] **P18.E · Exit review** — A12, A17, A21 and B08. The user can inspect exactly what transferred and what did not. **Recovery**. Freeze further switches and retain the last confirmed binding and separate histories.

## Milestone 6 • host reach and evidence

<a id="p19"></a>

### P19 · Termux, chroot, desktop and linked hosts

**After the relevant local features and host permissions are ready**. Confirm scope and align with Device Link. A local desktop CLI does not depend on this phase. See [Rust host contracts](docs/hosts.md).

- [ ] **App follow-up** — Register authorized handlers in the existing Go bridge, connect the Kotlin controls and verify packaged runtimes and actual linked devices. No new listener or executable.

- [x] **P19.1** Define a capability table for each host and workspace type. Implement explicit execution, storage, credential and consent owners. Do not infer remote grants from connectivity.
- [x] **P19.2** Route approved operations through the existing bridge with generation, revocation, flow control and resume. Support headless policy with no Kotlin process. Keep platform-specific operations on the proper device.
- [x] **P19.3** Exercise slow links, offline reconnect, duplicated events, credential expiry, migration, cancelled effects and inaccessible workspaces. Preserve linked and standalone histories independently.

- [x] **P19.T · Offline check** — Use isolated virtual phone, desktop and server identities. Inject partition, reordering, expired grants and lost acknowledgments. A remote write must never become a local write. Host simulations cannot establish real OS compatibility.

- [x] **P19.E · Exit review** — A16–A18 per supported combination. Existing offline and local-only paths remain usable. **Recovery**. Disable remote execution by capability and show the original target as unavailable.

<a id="p20"></a>

### P20 · Repeatable release gate

**Paused at the owner’s request.** See the [transfer handoff](progress.md#p20-transfer) and [evidence](evidence.md#run-020c). This review targets standalone Linux x86_64 under the [local offline release protocol](docs/release.md). Other targets receive separate evidence classifications. No binary publication or distribution is authorized by this review.

Apply this gate at every public milestone, including a CLI-only release. [Measurement and acceptance](docs/12-acceptance.md) defines the workload IDs.

- [ ] **P20.T · Offline check** — The proposed `cargo sim release` runs the cumulative offline suite and the separate stress profile for the release scope. Include regressions from earlier phases. Require zero external calls, zero real spend and no silent skips. Save the local evidence summary with unsupported cases and pending real-world checks clearly marked.

- [x] **P20.1** Freeze target matrix, package contents, minimum dependencies, supported models, provider coverage, protocol versions and feature claims. Re-evaluate notices, account terms and documentation.
- [ ] **P20.2** Attach evidence for all applicable A01–A23, B01–B11, provider and protocol rows. Record missing data explicitly and remove unsupported claims. A security or data-integrity failure blocks the affected release.
- [x] **P20.3** Verify recovery from interruption and rollback using synthetic stores. Establish how to export a readable history if an old binary cannot write the upgraded store. Keep a way to disable optional integrations.
- [ ] **P20.4** Publish a user guide for actual implemented behavior, known limitations, compatibility versions and resource costs. Release, distribution and external publication each need separate authorization.

- [ ] **P20.E · Exit review** — Record the exact target, revision, included features, evidence gaps, rollback path and release decision. Repeat for each target and release. Passing this review does not publish anything.

## First implementation handoff

P00 closed with the [accepted decisions](DECISIONS.md#accepted-p00-decisions). When implementation is requested, start with P01 only, ending in a deterministic CLI replay with one cancellable turn and a working offline runner. Move on after the event contract can explain duplicate delivery and cancellation. Record evidence, unresolved risks and the smallest recovery path after each phase. Avoid mixing protocol rollout, app migration and the first Rust workspace in one change.
