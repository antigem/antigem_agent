# AntiGem Agent evidence

[Progress](progress.md) · [Roadmap](ROADMAP.md) · [Acceptance cases and benchmarks](docs/12-acceptance.md) · [Simulation guide](docs/14-offline-testing.md)

This log records what was actually observed. Link entries from [progress.md](progress.md). Keep one entry per distinct scope or run group. Planning evidence can close a design step. It cannot establish a passing implementation, provider compatibility or device performance.

## Records

<a id="run-020c"></a>

### RUN-020c · 2026-12-28 · P20 partial checkpoint for PC transfer

**Stopped at the owner's request. No P20 pass or release authorization.** [Resume instructions](progress.md#p20-transfer) · [Reproduction guide](docs/release.md). The first trace failed the final stress case. The second trace passed 140 regular cases and event burst, then stopped after the first of five long-history waves. The second idle comparison stopped after its five-minute sample. The feature comparison stopped during the Rhai variant. No final network witness, final untraced P20 phase, cumulative or release report, complete feature comparison, new MCP or workflow benchmark, or combined review record was accepted.

- Base `4f96343`. Input SHA-256 `8be66b4b87a4c4aa455bfc193e58baa3fae99a82a680453075058f5884451dfe`. Locked Linux workspace checks passed 115 tests in each configuration with Rust 1.96.0. Formatting, warnings-denied Rustdoc, doc tests, strict Rust 1.97.0 Clippy, 18 CLI feature selections and the SDK checks passed. Rust 1.85.0 checked the main workspace and built the lean CLI. Rust 1.88.0 checked the separate SDK.
- The Linux terminal and operator regressions passed, including the independent SDK, ACP, MCP, child control, portable threads, host controls, 336 protocol mutations and 204 archive probes. All four focused P20 cases passed. [RUN-020b](#run-020b) records the actual cross-version rollback and the failed stress attempt.
- The macOS release CLI passed preview, replay and private-store startup with 39 targeted tests. Windows GNU cross-builds linked with the documented warnings. Android produced six CLI and three library cross-builds with all 36 segments aligned to at least 16 KiB. No real devices, linked services, provider accounts or vendor clients were verified. See [sizes and limitations](docs/release.md#other-targets-and-android-size).
- All running and paused jobs were terminated. The isolated guest was shut down. The owner requested a local checkpoint so remaining evidence can be produced on a different PC. The app, Kotlin, Go and real-device work remain separate.

<a id="run-020b"></a>

### RUN-020b · 2026-12-28 · P20 package checks and failed stress attempt

The Linux VM produced lean, default and full CLI executables. Cargo reported 47, 102 and 115 registry package versions including build dependencies. The local package and source fingerprints agreed. A real lean build of the schema-9 checkpoint `d6d2e34` created the fixture. The default candidate opened and upgraded it. The old CLI refused the upgraded copy without changing its SQLite digest. The new CLI exported readable text and JSON Lines. The old CLI opened the separate restored backup. The [dependency ledger](docs/releases/third-party.md) flags the missing standalone notice for the Rhai procedural macro.

The first full traced release ran with two competing compiler jobs. All 140 cumulative cases and the first three stress cases passed. The 100-child case exceeded its existing 60-second deadline at 60.40 s. The gate rejected the result and the network witness remained incomplete. The previous five untraced phase reviews had taken 49–52 seconds for this case. With the competing build paused and the other finished, the same traced optimized case at seed 37 passed in 53.77 s, with 100 requests to one loopback endpoint, 25,190 payload bytes, two concurrent children and 16,752 KiB peak. The workload and timeout were unchanged. Scheduling and storage contention can affect this threshold. The cause of the first timeout was not conclusively isolated.

The initial 30-minute idle comparison ran under build load. Each binary made 11 fresh launches with warm filesystem caches. Lean / default / full median readiness was 4,757 / 5,253 / 6,839 µs. Each retained one thread and three descriptors without a child or socket at all four samples. CPU ticks did not grow during the idle period. All three then completed the same replay. A separate quiet comparison and full retest are required for the review record.

<a id="run-020a"></a>

### RUN-020a · 2026-12-28 · P20 development

All four new cases passed in focused Linux debug runs. The first rollback fixture tried to skip an older queued send. The refusal was correct. The fixture now asserts that rejection, admits the queued head and verifies the identity of the next item after an interrupted upload. A failed schema upgrade kept the previous version. The transcript test handled 10,000 imported notes, a failed output writer and a split synthetic secret. A separate macOS test reconstructed a 24,000-character answer without leaking a tool payload.

The local VM had only the loopback interface. A preliminary independent trace of eight cases observed 34 connects to 19 loopback endpoints and zero outside destinations. The trace parser also rejected non-loopback and unrecognized endpoint samples. These counts describe the development subset only. Performance evidence requires an untraced run.

The Linux x86_64 main workspace passed a preliminary all-targets, all-features check with Rust 1.85.0. The separate pinned ACP SDK workspace passed the same target check with 1.88.0. Further checks and publication decisions belong in the final record.

<a id="run-019"></a>

### RUN-019 · 2026-12-28 · P19 host operations and linked histories

**Passed offline** on the isolated Linux VM in RUN-013. Working tree based on `6711561` for the standalone Rust receiver, viewer and operator controls. See [host contract](docs/hosts.md), [fixture inventory](docs/14-offline-testing.md#p19-host-operations) and [development findings](#run-019a).

- A16–A18 across all 18 virtual runtime and root combinations. Nine platform identities each had a chat-only and a project configuration. For every combination, independently created viewer and execution stores used matching session IDs, accepted one durable turn, lost the reply, recovered it on a new channel, displayed the completed result and revoked history access. Rejected 72 mismatched owner configurations. Neither an available runtime nor pairing granted service permission.
- A16 and A17. A confirmed refusal stayed refused. A desktop-side fixture changed a revision-bound file once with the existing Linux edit journal. A lost reply returned the original receipt after reconnect. The same-named phone file was unchanged. Rejected a changed body, another caller, old generation, replaced resource and changed trust revision. Interrupted helpers exited at four boundaries. Two fixture effects had occurred. Reconciliation of issued work did not execute them again.
- A05 and A18. Headless one-use policy required no UI process. Credential expiry, substitution, cross-peer cancellation, a mismatched decision, foreground loss and protected result disclosure were denied. Portable handoffs and host operations could not overlap. Three installations kept independent histories through migration, replacement owner, blocked activation and return. Schema v11 to v12 preserved a portable binding and queued local input. Disabling linked work preserved offline response and retirement.
- A21, A23 and B02. Sixteen unacknowledged pages retained at most 4 MiB in the tracked pool. The seventeenth subscription was refused. At zero remaining ordinary capacity, a new send was denied and control still cancelled an issued job. Dropped and forged acknowledgements, reordering, interrupted rendering and a partition never duplicated a rendered event. A secret split across model fragments stayed out of the page.
- The seed 37 stream replay delivered 85 ordered events in six pages, with 12 completed turns and one protected answer withheld. Reconnected after page two. The stalled-reader test released 4,194,304 bytes. Fifteen extra optimized processes passed seeds 0–4 for cancellation, slow replay and crashes, including 20 abrupt helper exits.
- Both Linux workspace configurations passed 114 tests each, including a fresh default run after the cross-platform contract test was added. Formatting, all-target checks, warnings-denied Rustdoc, doc tests, seven ACP tests, the SDK, 12 lean coordinator tests and all P13, P15, P17, P18 and P19 operator harnesses passed. Rust 1.96.0, locked offline. Strict Rust 1.97.0 Clippy passed both workspace configurations, 18 CLI selections and the SDK.
- Phase 55/55, cumulative 136/136, release 140/140 at seed 37 with every registered case, cleanup and zero external attempts. B11 peak RSS was 20,716 KiB and tracked peak 15,022,529 bytes. Median settled footprints were 17,924 / 20,528 / 20,628 KiB at 1K / 100K / 1M messages. Growth from 1K to 1M was 2,704 KiB. No positive growth from cycle ten to 100. All 15 processes released leases.

**Limits** — Tested the standalone Rust contract with independent stores and synthetic installation identities. The current Go service registry still requires explicit handlers. No physical devices, live links, Kotlin integration, OS-specific runtime guarantees or remote accounts were tested.

**Recovery** — Disable the affected capability and keep its original target unavailable. Reconcile outstanding work there, reconnect with fresh authority, and review any change of destination explicitly. Separate standalone sessions remain usable.

<a id="run-019a"></a>

### RUN-019a · 2026-12-28 · P19 development

The read-only review of the sibling's service, permission, scheduling and dispatch sources found metadata, agent status and project listing or watching in the named registry. No Rust mutation service is registered there. The [adapter](docs/hosts.md) stops at the trusted receiving handler. No Go, app, vendor process or device action ran.

The first migration run exposed a synthetic v10 fixture that still had the new tables. It now removes the v12 objects before v11. All 17 existing store tests passed again. Implementation checks also caught a name collision with the core page and receipt and a borrow that prevented rechecking an operation during a patch. The final API permits independent checks at effect journal boundaries and a single entry to the approved handler.

The nine focused Linux scenarios passed during development. The lost acknowledgement fixture used the real workspace journal on a disposable root. The control case rejected new data work at full ordinary capacity and still cancelled the active request. Four process exits left two physical fixture markers, two outcomes requiring manual resolution and no repeated effect. The independent macOS store run passed 19 tests, including a schema v11 upgrade preserving an overlay and queue and the 18-combination replay against the same Rust implementation. The lean CLI and local operator control script passed on macOS.

<a id="run-018"></a>

### RUN-018 · 2026-12-28 · P18 portable conversations

**Passed offline** on the isolated Linux VM described in RUN-013, from `1e70f3e` plus the P18 worktree. See the [operator guide](docs/portable.md), [case inventory](docs/14-offline-testing.md#p18-portable-conversations) and [development record](#run-018a), including the corrected SQLite writer contention and an initial timing failure.

- A12, A17, A21 and B08. Three scripted quota interruptions after turn 18 preserved the new request and original account queue without a summary call. A resumed peer received only approved turns 19–22. Session loss and a declined replacement preserved the last confirmed binding. Missing receipt, wrong proof, conflicting submission, cancelled proposal, duplicate acknowledgement and rollback after message insertion produced no duplicate delivery. Selected and summary-only transfers preserved unfilled gaps. The optional ACP client sent an exact approved block to the independently running fixture.
- Verified model change, actor, profile, account, authority, tools, memory and generation checks. A reviewed edit changed only the transmitted excerpt. Private, partial, attachment, continuation and raw tool records were excluded. Cutoff and purge invalidated cached disclosure. The ninth dispatch expired the oldest payload. Original histories survived unlink.
- `sim/thread_stress.py` checked 180 independent two-process dispatch races per host with seeds 1, 37 and 7919. Each approval had one winner. The four-destination model matched every disclosed turn and cursor, with 144 deliveries, 36 confirmed rejections and 12 declines per host.
- `sim/thread_scale.py` exercised the debug CLI with 1K / 100K / 1M synthetic turns, three Smart previews per size. The same payload allowance retained 35 messages at every size. On Linux with both ACP roles and Agent MCP the median times were 111,969 / 526,904 / 3,370,704 µs and maximum wait4 RSS 19,584 / 21,376 / 22,244 KiB. On macOS with no optional features, 69,749 / 642,048 / 6,347,204 µs and 5,772 / 8,188 / 8,192 KiB. These include startup and may include launcher memory. Concurrent compilation was active. They establish no relative platform speed or settled footprint.
- Rust 1.96.0, locked offline, both workspace profiles passed 112 tests each on the final change. All-target checks, format checks, warnings-denied documentation, doc tests, seven ACP tests, the independent SDK, twelve lean coordinator tests, the new operator terminal and all P13, P15 and P17 terminal regressions passed. Strict Rust 1.97.0 Clippy passed both workspace selections, 18 CLI feature combinations and the SDK.
- Final phase 36/36, cumulative 127/127 and release 131/131 at seed 37. Verified the full registered inventory, cleanup and zero external attempts. Fifteen additional optimized processes passed the quota round trip, policy and ACP cases at seeds 0–4. The 100K handoff case retained 2,097,152 charged preview bytes, with a tracked process peak of 7,515,050 bytes.
- B11 peak RSS was 20,640 KiB with a tracked peak of 15,022,529 bytes. Median settled footprints were 17,612 / 20,208 / 20,180 KiB at 1K / 100K / 1M messages. Growth from 1K to 1M was 2,568 KiB. No positive growth from cycle ten to 100. All fifteen processes released leases.

**Limits** — Native accounts were scripted. ACP v1 does not attest to a portable history cursor. The trusted host supplies independent evidence, including costs, external effects and terminal observations. Real vendor sessions, the app picker and linked devices remain unconfirmed.

**Recovery** — Freeze the visible thread. Preserve both original histories and their queues. Decline any undelivered proposal, resolve issued work against the original peer and create a separately reviewed destination after native loss.

<a id="run-018a"></a>

### RUN-018a · 2026-12-28 · P18 development

On the isolated Linux VM, the six focused debug simulations passed. The 100,000-turn case used two endpoints and a contiguous exclusion of 2–99,999. It also exercised a bounded recent selection. Three rotated quota paths preserved the old queue. The ACP fixture checked the actual text block in a separate process. The upgrade from synthetic schema v10 retained history and a queued send. A forced failure after writing both target messages and the sparse receipt index rolled everything back. The same confirmed result then committed once.

Review identified two identity hazards. Receipt IDs can overlap across native peers, so the key includes the originating session. A deleted thread ID now leaves a digest to fence stale handles. Tests also cover eligibility after an edit, duplicate approval, mismatched replies and lost peer state.

On macOS x86_64 with Rust 1.96.0, all 17 store tests, the lean CLI build, the [operator guide](docs/portable.md) JSON example and separate-process command checks passed. The independent Python model checked four synthetic identities over seeds 1, 37 and 7919. Each had 60 two-process races with one winner each, 48 confirmed deliveries, 12 quota rejections and four declined proposals. The model and the CLI agreed on all selected turns and final cursors. No real peer or account was involved.

An additional 100K-turn macOS probe attempted to reserve an independent SQLite writer during preview. All three attempts were blocked with the original immediate transaction. Switching long scans to deferred snapshots allowed all three reservations. Freezing the thread from a separate process during dispatch caused three Busy results with no emitted body. All 180 two-process dispatch races passed again after this change.

The first Linux all-features run during parallel compilation timed out in the pre-existing worker clock check. That test charges elapsed wall time less exactly 70 ms of reported approval wait, leaving about 45 ms beyond a 125 ms timer. It passed 30 consecutive isolated repetitions and ten full worker-suite repetitions with no code or timeout changes. Both workspace configurations subsequently passed. The initial failure is consistent with scheduling delay. Its precise cause was not instrumented.

<a id="run-017"></a>

### RUN-017 · 2026-12-28 · P17 Agent MCP server

**Passed offline** on the Linux VM described in RUN-013, working tree based on `fcef072` for `P17: Authenticate scoped MCP delegation and enforce caller budgets`. See [wire and security boundaries](docs/agent-mcp.md), [fixture guide](docs/14-offline-testing.md#p17-agent-mcp) and [early findings](#run-017a).

- A05, A11, A16 and B08. Verified wrong audience, wrong credential, unbound caller, stale expiry, recursive target, forged identity, unauthorized methods, conflicting nonce and cross-caller denial. Two connections with the same grant scope raced for the remaining 10 units. One reservation won. A lost spawn response produced the same opaque child ID and one native request. The direct and MCP cases had the same grant, two rejections, summary and measured charge. No parent model request was made.
- The P09 production hub and P17 service negotiated the 2026-07-28 and 2025-11-25 paths in a byte-stream integration test. The independent terminal exercised a same-user Unix socket, operator consent and a loopback child. The API credential and private transcript were unavailable to the MCP caller.
- Both workspace configurations passed 111 tests with Rust 1.96.0, including both wire versions. Locked offline formatting, all-target checks, warnings-denied Rustdoc, documentation tests, lean coordinator tests and Rust 1.97.0 strict Clippy passed, including 18 CLI feature selections and SDK checks. The ACP, child and MCP CLI regressions passed. The operator harness proved that a newly started service on the original tree with a fresh credential returned the same receipt and result without another upload.
- The P17 selection passed 33/33. Fifteen more optimized processes across seeds 0–4 covered competing admissions, lost spawn replies and cancelled waits. The five lost-reply runs together observed exactly five native requests.
- Cumulative 121/121, release 125/125. Seed 37 reports covered every registered case, with cleanup and zero external attempts. B11 peak RSS was 20,264 KiB, tracked peak 15,022,529 bytes. Median settled footprints were 17,516 / 19,896 / 19,896 KiB at 1K / 100K / 1M messages. Growth was 2,380 KiB. No trial grew from cycle 10 to 100. All 15 processes released leases.

**Limits** — Only locally controlled callers and scripted provider or native peers were exercised. Same-user OS access is a separate trust boundary. No public listener, remote authorization, live account, app or vendor integration was verified.

**Recovery** — Revoke the server credential and preserve direct controls. Inspect original effects and the original tree. Use a fresh scoped grant and the same nonce for a missing reply. Never resubmit an uncertain operation under a new identity.

<a id="run-017a"></a>

### RUN-017a · 2026-12-28 · P17 development

A development compile identified a conflicting receipt type. The server now decodes only the child handle for its public response. The first CLI check showed the command parser had no dispatch entry. Connected the Linux subcommand and exercised it through a pseudo-terminal. All five debug cases passed, including duplicate delivery, two unprivileged caller scopes, no recursive parent, cancelled wait, expiry, direct permission parity and one reservation across two simultaneous transports. The Rust P09 client and P17 server also passed both negotiated versions over a local byte stream.

<a id="run-016"></a>

### RUN-016 · 2026-12-28 · P16 native adapter contracts

**Passed offline** on Linux x86_64 in the isolated VM described in RUN-013. Working tree based on `21622b4` for `P16: Preserve native child identities and fence Teams and Jarvis queue ownership`. See [adapter contracts](docs/native-adapters.md), [fixture inventory](docs/14-offline-testing.md#p16-native-contracts) and [development evidence](#run-016a).

- A05, A11, A17 and B08. Each family received an exact registration, one focused assignment, rekey, repeated event, provider activity, detach and successful reattachment. Tool denial and operator approval stayed separately scoped. Unsupported resume, stale attachment, changed account, missing send acknowledgement and unconfirmed interruption retained review. Read-only inspection after a lost acknowledgement did not send work. Alternative executor and main-category counters remained zero.
- The five pairs of scripted writers admitted one write per path each. Native stop confirmation invalidated late approvals. A separate queue owned by a different consumer could not read a report, stop the child or take over the existing queue. A competing tree was refused. The original mapping, completed report and withdrawal survived reopen.
- Store v10 added global claims in the same private database. A synthetic migration retained v9 history and a task tree, rolled back an interrupted claim, accepted identical re-entry and rejected conflicting owners. The lean coordinator tree excluded ACP, MCP, native HTTP and TLS.
- Rust 1.96.0, locked offline. Lean coordinator checks passed 12 tests, both workspace configurations passed 110 tests, and the seven ACP tests, format checks, all-target checks, Rustdoc and doc tests passed. Rust 1.97.0 strict Clippy passed both workspace configurations, the SDK workspace and 16 CLI combinations. Repeated SDK, recovery, two-role picker, child terminal and interrupted-owner tests. The optimized P16 selection passed 39/39.
- Fifteen additional optimized processes rotated the five families with seeds 0–4. Each seed passed native-contention, native-loss and native-queues. The fixtures recorded 50 concurrent-branch requests, 20 requests with injected loss or stale identities and five queue-owner checks.
- Seed 37 cumulative 116/116, release 120/120. Every registered scenario reported cleanup and zero external attempts. B11 peak RSS was 20,108 KiB and tracked peak 15,022,529 bytes. Settled medians at 1K / 100K / 1M messages were 17,320 / 19,708 / 19,872 KiB, growth 2,552 KiB. All 15 processes released their leases with no observed increase from cycle 10 to cycle 100.

**Limits** — All five services were scripted. No vendor executable, app team runtime, Go service or device was contacted. Reported activity is distinct from owned children. The simulated writer fixture verified authorization and effect closure without editing a real project.

**Recovery** — Withdraw the affected target. Keep direct chats separate. Reattach for observation only with the last acknowledged identity, reconcile unknown effects on the original host, then admit new work only under a reviewed binding.

<a id="run-016a"></a>

### RUN-016a · 2026-12-28 · P16 development

Reviewed the existing native session interfaces without app changes. The first compile required the coordinator-specific event page and explicit string conversion for a typed child ID. All six focused debug simulations subsequently passed. The contention test kept one authorization live until the other writer was refused. A separate macOS store test passed a synthetic v9 upgrade, preserved a transcript and tree, rolled back a failed claim and refused a conflicting root. These are Rust and simulated-host observations only.

<a id="run-015"></a>

### RUN-015 · 2026-12-28 · P15 standalone ACP client

**Passed offline** on Linux x86_64 in the same isolated VM as RUN-013, working tree based on `6abfaf4` for `P15: Launch reviewed ACP profiles and route scoped external children`. See the [client ledger](docs/acp-client-v1.md), [fixture guide](docs/14-offline-testing.md#p15-outbound-acp) and [development record](#run-015a).

- A05, A07, A11 and A15. The picker refused stale launch review, an unsafe environment, wrong executable digest, unsupported protocol and absent service capabilities. One adapter accepted the chosen server declaration, dynamic model and Boolean selections. Replaying then resuming produced two local transcript messages, with no cross-account access. A refused action in the ACP coordinator child consumed one mediated request allowance and could not be approved by peer text. The one task had a single upload and no parent model request.
- A06, A17 and A23. Fenced an overlong frame, stale recovery cursor, unsolicited client write, unlisted file, symlink and duplicate permission callback. A cancelled permission returned cancelled and late output was excluded. An unrelated profile completed after a peer death. A simulated login does not prove the external account. Neither a registry record nor discovery launched an installer.
- Both Linux workspace configurations passed 109 tests including malformed control shapes and duplicate IDs. Formatting, all-target checks, strict Rust 1.97.0 Clippy for both feature sets, 16 CLI combinations and the separate SDK, documentation tests and warnings-denied Rustdoc passed. The client-only ACP crate passed its own tests. The default CLI tree excluded the client and simulator. Enabling the client added the Rust ACP crate and no upstream SDK to the CLI.
- The independent 5.10.0 SDK, local recovery, delegation and interrupted owner harnesses passed. The two-role CLI test passed the Rust loopback, adapter and child exchanges. A separate repetition immediately after the default workspace test used a binary lacking ACP and closed the PTY before launch. Rebuild both CLI roles immediately before the PTY test.
- The feature-restored PTY rerun passed all three paths. The final phase selection passed 27/27. Five fresh optimized processes per case for isolation, cancellation, delegated review, file/form services and lost reply also passed (seeds 0, 1, 7, 36, 7919). The scheduling is fixed for these peers. Median process wall times ranged from 705,635 to 1,653,597 µs. The wait4 peak including the harness launcher was 18,032 KiB. This does not cap an external process.
- Seed 37 cumulative 110/110, release 114/114. All registered fixtures were present, cleanup succeeded and external attempts were zero. B11 peak RSS was 19,864 KiB and tracked peak was 15,022,529 bytes. Median settled memory was 17,016 / 19,572 / 19,680 KiB for 1K / 100K / 1M messages. Growth was 2,664 KiB, with no increase from cycle 10 to 100 and all leases released in 15 processes.

**Limits** — Only controlled local agents and adapters were used. Live vendor agents, credentials, installed registry entries, managed Go and Kotlin operation and device behavior remain unconfirmed. A trusted child can act outside the mediated tool and billing limits. No v2 support.

**Recovery** — Disable the affected profile and keep the original private history. Check external state before recording any resolution. Lost delivery cannot silently launch a replacement, change accounts or repeat work.

<a id="run-015a"></a>

### RUN-015a · 2026-12-28 · P15 development

The Linux debug client passed catalog-only discovery, negotiation, dynamic option selection, exact MCP selection, reload and resume, a peer crash while another process remained usable, cancellation at a permission request and scoped coordinator delegation. The first simulation compile needed an explicit string error type. File and form checks subsequently passed for one approved excerpt, denial, symlink refusal, absent write support and URL-mode refusal. A separate PTY test connected the client CLI to the server CLI for a local command and verified one history copy across replay. The scripted adapter and delegated child exchanges both passed in that harness. These were local processes with synthetic accounts.

<a id="run-014"></a>

### RUN-014 · 2026-12-28 · P14 embedded Rust host

**Passed offline** on the working tree based on `0f4ed95` for `P14: Bind embedded viewers, provider callbacks and device grants to one Rust session`. See the [host contract and audit](docs/embedded.md), [fixtures](docs/14-offline-testing.md#p14-embedded-host) and [development checks](#run-014a). Linux VM as in RUN-013, with no network adapter and a private unprivileged user. All request bodies and responses were synthetic.

- A01, A17, A18, A22, B02 and B09. Reattachment preserved unacknowledged effects and a single queue receipt while rejecting an old viewer. A 12-second cooldown retained 7 seconds after rotation. A single 5-second extension applied to the current attempt. A forged destination, wrong revision and revoked URI never dispatched. A bytewise streamed response produced one slow warning. Stopping after upload preserved review. A separate process exited at the post-upload boundary with code 79. The reclaimed store blocked another send.
- A09, A10, A14, A23 and B07. Scoped manual memory, data-only skill inspection, normalized image ranges, a volatile loopback question during a main request, cancellation on viewer detach, full ordinary reservations and 100 rotations. The side material was absent from the export. The lean dependency tree excluded the native HTTP client, Tokio, packages, media, MCP, ACP and delegation.
- API 24 compile-only probe with Rust 1.96.0 prebuilt targets, NDK r27b and `bash sim/embedded-probe.sh`. The first minimum builds preceded the optional integrations. Final stripped Rust dylibs with LTO off measured 5,129,120 / 6,795,416 / 7,035,000 bytes for ARMv7 / ARM64 / x86_64. A local Python gzip comparison gave 2,592,537 / 2,810,557 / 2,947,267 bytes. All 12 LOAD segments had at least 16 KiB alignment. The normal ARM64 library exceeded the aspirational 5 MiB goal. Rust metadata and exported Rust symbols are included. These figures cannot establish JNI loading, app download size or installed cost.
- Repeating the same minimum build with `CARGO_PROFILE_RELEASE_OPT_LEVEL=s CARGO_PROFILE_RELEASE_CODEGEN_UNITS=1` reduced the three measurements to 4,990,884 / 6,422,976 / 6,469,624 bytes. The 12 LOAD segments retained alignment. The ARM64 goal remains open for a measured platform shim. No release profile changed.
- Both locked offline workspace configurations passed 108 tests each. The two lean host tests also passed on macOS x86_64 and Linux. Formatting, all-target checks, Rustdoc with warnings denied, doc tests, Rust 1.97.0 strict Clippy for default and full workspace targets, the SDK, 13 CLI selections and the embedded lean, skills, media and side variants passed. Repeated the independent ACP client, local recovery, coding terminal, side terminal and interrupted-child tests. `cargo sim phase P14` passed 32/32.
- Seven additional optimized cases (rotation, retry, grants, interrupt, exit, side and pressure) passed with seeds 0, 1, 7, 36 and 7919. Across those 35 processes the highest wait4 RSS including launcher was 18,000 KiB. This is a harness measurement. The release host pressure case reached 63,438,848 tracked bytes with one refused reservation, two evictions and 100 rotations.
- Seed 37 `cargo sim all` passed 103/103 and `cargo sim release` passed 107/107, with all registered cases present, successful cleanup and zero external attempts. B11 had peak RSS 19,840 KiB and tracked peak 15,022,529 bytes. Settled medians at 1K / 100K / 1M messages were 17,048 / 19,604 / 19,560 KiB, a 2,512 KiB increase from 1K to 1M. All 15 trials released their leases and none grew over cycles 10–100. These are the shared Rust workload results. There was no managed heap in the VM.

**Limits** — Measured Rust dylibs and simulated hosts only. JNI, actual device grants, Kotlin integration and managed allocations, UI accessibility, updated app settings and real device lifecycle remain deferred. No live service or vendor integration was tested.

**Recovery** — Disable admission and preserve the original store, queue and owner. Interrupt pending work through the service. Claim on owner replacement, inspect uncertain operations at their original destination and reconcile without replay.

<a id="run-014a"></a>

### RUN-014a · 2026-12-28 · P14 development

The first rotation fixture found the unacknowledged range growing during a detach. Keeping the original View cursor and offer fixed the range. The fresh batch can indicate more work without changing the offered events. Debug checks then passed for rotation, duplicate delivery, cooldown, one-time extension, stale and revoked document grants, in-process handlers, post-upload interruption, abrupt exit 79, scoped media, skill inspection, memory, pressure and 100 reattachments. The first side fixture assumed the synthetic non-network URL, which failed for the loopback peer. It was changed to compare the preview with the actual reviewed destination. The isolated side exchange passed and exported no side text. A stale development binary reported no matching scenario and a release compile begun before the side feature was added lacked those methods. Only the complete final build counts for acceptance.

<a id="run-013"></a>

### RUN-013 · 2026-12-28 · P13 Linux ACP agent exit

**Passed offline** on the working tree based on `d6d2e34` for `P13: Complete scoped ACP v1 editor services and recovery`. The [server guide](docs/acp-agent.md), [v1 agent ledger](docs/acp-agent-v1.md), [client ledger](docs/acp-client-v1.md) and [scenarios](docs/14-offline-testing.md#p13-editor-checks) identify the supported surface. See [development checks](#run-013c) and [the writer race](#run-013d).

- Ran as an unprivileged user in a four-vCPU Linux x86_64 6.12.117 VM with 4608 MiB assigned, no network adapter, loopback only, private synthetic stores and preloaded locked dependencies. Rust 1.96.0 for Linux checks and builds. Formatting, both all-target checks, 106 workspace tests with defaults and 106 with all features, Rustdoc with warnings denied, documentation tests and the six focused transport tests passed. Strict Clippy with Rust 1.97.0 passed both all-target configurations, the independent SDK and 13 CLI selections including agent alone and combinations with media, MCP or delegation. The separate macOS 13.7.8 x86_64 transport tests and CLI compile checks also passed.
- A05–A07, A10–A11, A14–A15, A17 and A22. Used the production agent, synthetic HTTP, editor and local MCP peers. The independent v1 SDK client passed 100 consecutive debug launches after the writer fix. `sim/acp_terminal.py` verified one upload, a lost response, exclusive owner export, correct cursor, stale and duplicate resolution, and rejected access under a different editor ID. Both uncertain write and unknown provider delivery blocked repetition.
- A23. The final `cargo sim phase P13` passed 44/44 including 19 editor cases. The interrupted replay held its session slot and a new load delivered 400 updates for 200 turns while retaining 32 updates on the fixture side. Tracked process peak was 4,140,030 bytes for that isolated run. Six transport tests included stopping pending work at a full 60 MiB ordinary allocation.
- Linux terminal regressions passed for the command-line coding loop, hidden credential, supervised jobs, media, context, MCP, workflows with and without Rhai, packages and all four child scripts. The default release CLI measured 19,702,696 bytes. Baseline, ten policy previews, catalog rollback and pinning, 336 protocol probes, package example and 204 archive probes passed.
- Android API 24 cross-builds used NDK r27b and the `sim/android-probe.sh` matrix with Rust 1.96.0 prebuilt target libraries via a local sysroot in place of building std from source. Lean and portable CLI bytes were 3,738,684 / 7,351,780 on ARMv7, 4,900,440 / 10,350,880 on ARM64 and 5,257,944 / 11,427,192 on x86_64. All 24 LOAD segments had at least 16 KiB alignment. These are cross-link checks only.
- The 11 completed-replay launches of the default release CLI reached readiness in 1,196–1,429 µs, median 1,241 µs. Each had one thread and no child at readiness. The optimized ACP build was 22,968,072 bytes and passed the same standard SDK exchange. Compilation of that separate build overlapped part of the long-chat run. Interpret elapsed times as VM observations.
- `cargo sim all` passed 95/95 and `cargo sim release` passed 99/99. Checked each report against the registered case inventory, seed 37, successful cleanup and zero external attempts. The 19 P13 cases recorded 60 assertions. B11 ran all 15 processes, with peak RSS 19,444 KiB, tracked peak 15,022,529 bytes, and settled medians 16,876 / 19,352 / 19,280 KiB at 1K / 100K / 1M messages. Growth from 1K to 1M was 2,404 KiB. No run grew from cycle ten to cycle 100. All leases were released.

**Limits** — Only synthetic providers and editor fixtures were used. A client terminal acts under its own authority. ACP v1 offers no atomic buffer comparison and replacement. The client must keep volatile requests private. No v2, commercial account, vendor editor, phone runtime or app integration is established.

**Recovery** — Stop new admissions. Preserve the original root, settings and private store. Inspect the client and upstream receipt, then use `acp-recover` with the reviewed cursor. Disable the service or extension for subsequent sessions. Omit the agent feature to remove the entry point.

<a id="run-013d"></a>

### RUN-013d · 2026-12-28 · P13 protocol races and independent checks

- A second SDK run failed with -32004. Repeating the unchanged debug binary failed 2 of 30 launches. A deterministic [transport test](acp/tests/rpc.rs) held flush after a complete line was visible and reproduced the stale busy ID. The writer now retires the admitted call in output order before exposing its response. An error for a duplicate pending ID cannot retire that call. The modified binary passed all 100 independent SDK launches and the [operator recovery test](sim/acp_terminal.py).
- All six transport tests passed on Linux and macOS with Rust 1.96.0. They include a full ordinary memory pool with control cancellation still available. Lean and ACP-feature CLI checks passed on macOS. The Linux server is target gated, so these checks establish no macOS editor integration.
- The first strict Clippy run with 1.96.0 reported two existing nonminimal Boolean expressions in the MCP OAuth module. The P12 reference compiler, 1.97.0, passed strict Clippy for all workspace targets with default and all features, 13 CLI feature selections and the independent SDK workspace. No lint was suppressed.
- A missing editor acknowledgement had four approvals. The first fixture expected a fifth provider review that would have sent the uncertain result onward. Corrected the assertion and confirmed one write callback followed by a review hold. The stdio MCP case passed after verifying the digest, exact arguments, a host-only credential, paged discovery and one approved lookup.

<a id="run-013c"></a>

### RUN-013c · 2026-12-28 · P13 resumed from d6d2e34

Used a local x86_64 Linux 6.12.117 VM with no network adapter, unprivileged test account, ephemeral loopback and Rust 1.96.0. Prepared the locked workspace and independent SDK caches outside the VM. No app checkout, provider token or vendor agent was available to the simulation.

- The first development run of `acp-files` stopped at the missing unsaved text assertion. The native gate allowed the inner read while service resolution required Ask. Limited the exception to matching editor and native reads with identical arguments. The outer gate still asks and both proposals are checked at dispatch. `acp-files` and `acp-stale` passed with and without an intervening document change.
- The first restricted-path fixture expected a follow-up disclosure for a protected filename. The workspace refused disclosure, so the scripted peer timed out. Used an ordinary filename under an explicit deny rule and tested a symlink separately. The corrected fixture observed an unexpected callback on a second limited read after reopening. Sharing policy counts across the loaded agent fixed this. `acp-restricted` passed, including the native output filter.
- Debug checks passed for a form, plan and terminal, cancellation followed by kill and release, two concurrent sessions, change of model and reasoning, pagination, interrupted replay and 400 subsequent replay updates, image input and generated image replay, HTTP MCP, authentication expiry and a lost provider reply. The interrupted operations remained in review without a repeat request. The independent SDK built offline. An early release compilation that started before enabling the simulator’s Tokio virtual-time support could not resolve its clock functions. Rebuild from the final manifest for acceptance.

<a id="run-013b"></a>

### RUN-013b · 2026-12-28 · P13 partial checkpoint

The debug simulator passed seven individual cases with seed 37. These were `acp-standard`, `acp-replay`, `acp-refusal`, `acp-cancel`, `acp-auth`, `acp-extensions` and `acp-control`. The replay case restored 200 local turns with 400 updates. The cancellation case exercised a late permission reply and an interrupted stream. The scoped control case returned the same child receipt after retransmission. The all-feature ACP crate passed focused strict Clippy. At the pause both workspaces passed formatting checks, the four ACP transport tests passed again and the independent standard SDK client passed with the feature-enabled debug CLI. See [earlier feedback](#run-013a).

From the repository root, build the debug CLI with `--features acp-agent` before the SDK client. The independent checker uses Rust 1.88 or newer. Populate its cache once if missing with `cargo fetch --manifest-path sim/acp-compat/Cargo.toml --locked`. Use these commands for the offline run.

```sh
CARGO_TARGET_DIR="$PWD/target/acp-compat" cargo build --manifest-path sim/acp-compat/Cargo.toml --locked --offline
env -i target/acp-compat/debug/antigem-acp-compat debug
```

The pinned [Rust SDK 5.10.0](https://docs.rs/agent-client-protocol/5.10.0/) and [schema 1.26.1](https://docs.rs/agent-client-protocol-schema/1.26.1/) were used as a local editor against a synthetic loopback provider. This is partial evidence only. The final P13 feature matrix, optimized suites and exit review remain pending. No live editor, paid provider, app or device was tested.

<a id="run-013a"></a>

### RUN-013a · 2026-12-28 · P13 development feedback

Four transport tests passed for fragmented UTF-8, parse and capacity errors, ID separation, cancellation, EOF and writer backpressure. Fifteen store tests passed after schema v9. A minimal Linux stdio build passed a standard-only exchange with Rust SDK 5.10.0 and schema 1.26.1, including a real permission callback, one loopback provider request, close and full reload. The first SDK fixture compile needed the protocol version imported from the schema root. The SDK is isolated in a separate test workspace. This is evidence for the exercised methods only.

<a id="run-012"></a>

### RUN-012 · 2026-12-28 · P12 standalone exit

**Passed offline** on Linux x86_64 with Rust 1.97.0, working tree for `P12: Coordinate isolated Rust children with scoped approvals and tree budgets`. Added the [standalone delegation console and coding tools](docs/delegation.md), exact model and role selection, an exclusive SQLite v8 tree ledger, scoped events and decisions, child transcripts, per-route and aggregate holds, controlled history and memory, image generation and edits, isolated worktrees, MCP and workflows.

- Both locked offline workspace configurations passed 100 tests, including the permission preview and 13 authority regressions. The coordinator also passed with optional features off. Formatting, all-target workspace checks, strict Clippy with both feature selections, eight additional CLI feature combinations, Rustdoc with warnings denied and documentation tests passed. Cargo metadata listed 12 GPL-3.0-or-later workspace packages. The only new lockfile package was the coordinator.
- A05, A07, A11, A17 and A22. Used [the P12 scripts and harnesses](docs/14-offline-testing.md#p12-child-sessions). Verified both release orders for the 100-unit budget, a 35-unit initial spend and 20-unit final charge leaving 45. A shared 12-second cooldown had 7 seconds left at the 5-second mark. An unrelated account progressed. Tests covered override versus pin, model visibility and suggestions, timeout without cancellation, cascade cancellation, expired clients, stale approvals and decision ownership, cycle rejection, role and memory revocation, queued steering, account isolation and exact route recovery. See [development findings](#run-012b).
- A10, A14 and B08. Two writers competed for the same revision while a side question and a limited account ran. One approved patch succeeded and the other was blocked. The main transcript was unchanged. The media peer received one generation request and one masked edit, with separate artifact scopes and a combined synthetic estimate of 40 millionths. The parent image path also refused an over-budget upload. The child MCP, structured and restricted Rhai paths passed through individual approvals including a changed-file conflict. The original terminal, credential, job, image, context, MCP, workflow and package tests passed.
- A23. A full 60 MiB ordinary pool blocked image intake, preserved cancellation of two active and two queued tasks and allowed a thumbnail after release. Five extra optimized 100-child runs (seeds 0, 4, 7, 36, 7919) each issued 100 loopback requests with 25,190 request bytes and two active children at peak. Drain time ranged from 673,728 to 877,585 µs, median 698,536 µs. Peak VmHWM reached 16,112 KiB and tracked reservations peaked at 19,564,899 bytes. The seven non-stress P12 cases also passed ten more seeds each.
- The release CLI passed the credential, owner-crash, delegation and child service scripts. The baseline, 10 policy previews, catalog checks, 336 protocol probes, package example and 204 archive probes passed. The default Linux binary measured 19,919,816 bytes. The median ready time in 11 completed replay launches was 1,464 µs, with one thread and no child process. Cargo trees excluded the simulator and the bare CLI omitted coordination. A marker scan found no selected fixture strings in the release binary.
- Android API 24 lean and portable cross-builds passed all 24 LOAD segment checks for 16 KiB alignment. ARMv7 sizes were 3,795,684 and 7,401,076 bytes, ARM64 5,033,784 and 10,513,576 bytes, x86_64 5,389,496 and 11,549,112 bytes. The terminal executor was exercised on Linux only.
- The optimized P12 selection passed 41/41, cumulative 76/76 and release 80/80. Seed 37 reports had no external attempts and successful cleanup. Under B11 revision 2 all 15 fresh processes ran two children, the volatile request and the 32-pixel preview. Peak resident memory was 19,144 KiB and tracked peak was 15,022,493 bytes. Settled medians were 15,928 / 18,360 / 18,740 KiB at 1K / 100K / 1M messages. Growth from 1K to 1M was 2,812 KiB. No trial grew between the tenth and hundredth cycle. All released their leases.

**Limits** — All model and service responses were synthetic. The simulated worktree had a Git marker. No branch management, automated merge, external agent execution, real provider billing, Kotlin, Go or device behavior was established. An independently authorized stdio process can act outside mediated resource limits.

**Recovery** — Block automatic work or disable spawning, cancel the affected branch and inspect its original host, session and operation receipts. Resume only a confirmed unsent assignment. Reconcile uncertain delivery with the service, then close the partial report without replay. Export any required transcript before deletion.

<a id="run-012b"></a>

### RUN-012b · 2026-12-28 · P12 execution and review

All thirteen focused authority tests passed with the optional features. They covered permission scope, single-use choices, missing providers, disabled automatic work, interrupted uploads, changing policy, forgotten memory, lost receipts, stale owners and package roles. The terminal tests also exercised restart during approval, independent owner decisions, isolated worktree writes, an intervening edit, scoped MCP connections and nested workflow steps. The first 100-child debug workload spent 14.32 s draining the queue, with two active slots. An indexed deadline and count queries reduced this to 3.40 s in a subsequent development run with the same request count. These observations are local debug timings.

Review exposed several issues. A Rhai fixture used an unquoted reserved key. Correcting it exposed a working-set refusal under the default child share. The host now projects the worker and tool costs before setting data and parallelism limits. Structured and Rhai terminal paths both passed. A memory fixture originally attempted to forward history containing a remembered fact between different accounts. The existing rejection was correct. There are now separate refusal, same-account success and post-revocation tests.

A two-account loopback peer revealed that the child inspector rejected even the masked authorization field. The revised preview describes host-provided fields separately and preserves the reviewed payload. After this fix a fragmented response echoing both synthetic credentials showed a sibling credential in a child export. The shared redaction set now applies before the text decoder and storage. Three alternating requests passed with exact account headers and neither synthetic credential present in the inspector, report, export or private files. No real credential was used. A subsequent parent-image probe confirmed that a shared limit of 20 units refused the 20-unit image after a one-unit parent hold and that 50 units allowed it. An overlapping development build saw the updated CLI with the previous media interface. It was rerun after the two crates were rebuilt. Full exit checks are recorded separately.

Seed 0 of the initial budget race exposed a fixture issue. Yielding a future did not guarantee the specified first actor. The coordinator admitted exactly one application, while the assertion expected a particular winner. Revision 2 uses a barrier and a notification to control release order, verifies the identity of the winner and still checks the rejection, balance and settlement. Fifteen debug seeds then passed.

A process exit after upload left the child session in dispatch even after the tree had been reconciled. The new transaction closes the transcript together with the partial report and accounting. The regression passed after injecting a SQLite abort between those changes and verifying rollback, a single upstream request, export and deletion. The parent media harness also passed four repetitions after switching from an incomplete terminal read to parsing the complete accounting object.

<a id="run-012a"></a>

### RUN-012a · 2026-12-28 · P12 development feedback

Seven initial coordinator tests passed with all optional features. The tests exercised locks, caller isolation, competing reservations, stale receipt recovery, a parked parent freeing its only active lane, cancellation during approval, ordered mail and shared time limits. The first schema v8 build passed all 15 store tests. An initial compile found an incorrect Rc comparison and a private cleanup method. Both were corrected. Production execution and end-to-end testing remain open.

<a id="run-011"></a>

### RUN-011 · 2026-12-28 · P11 standalone exit

**Passed offline** on Linux x86_64 with Rust 1.97.0, working tree for `P11: Add scoped package inspection, skill grants and offline rollback`. Added the optional [package CLI](docs/packages.md), data-only layout conversion, private archive staging, repository approval, revision locks, schema v7 package storage, skill loading, reviewed declarative hooks and MCP imports. Unknown code and unbound roles remain inactive.

- The locked offline workspace passed 86 tests with defaults and 86 with all features. All 12 standalone package tests passed with the network reader disabled. Formatting, strict Clippy, Rustdoc, documentation tests, lean, network and package configurations passed. The bare CLI dependency tree excludes the archive readers. The optimized P11 selection passed 22/22, cumulative 69/69 and release 72/72. Five more seeds each passed the five new [package cases](docs/14-offline-testing.md#p11-package-checks). All reports showed cleanup and zero external attempts.
- A13, A05 and A07. Eleven synthetic layouts, two marketplace formats, pinned and moving refs, ambiguous paths, token stripping, hostile ZIP and tar inputs, unsafe commands, metadata collisions, optional and missing requirements, signature and digest mismatches and scope limits passed. The interrupted pointer change preserved all prior grants, concurrent activation had one winner and rollback transferred zero authorizations. The release CLI exercised the example through removal of its source and offline recovery. The archive harness completed 204 mutated and truncated inputs without a crash or activation. The terminal driver checked explicit and model selection, unshared references, approved hook and MCP use and concurrent revocation. Existing terminal, credential, job, media, side, MCP, workflow, policy, catalog and 336 protocol probes passed.
- Metadata portion of B04. Five additional optimized `package-index` processes with seeds 15 through 19 each imported 1,000 skills and loaded one selected body. Median initial integration lookup was 94 µs. The first page took 792 µs at the median. Pages held at most 20 entries and 4,705 serialized bytes without body text. Peak resident memory reached 14,184 KiB including setup. The tracked reservation peak was 18,786,986 bytes.
- A23 and B11. The 15 matched trials had settled medians of 12,784/12,780/12,796 KiB for 1K/100K/1M messages, peak 13,148 KiB, tracked peak 13,127,158 bytes and no retained reservations at close.
- Linux default CLI size was 16,865,960 bytes. Ready time in the completed replay had a median of 777 µs over eleven launches with one thread and no children. API 24 Android lean and portable builds passed the 24 segment alignment checks. ARMv7 sizes were 3,788,588 and 7,381,900 bytes, ARM64 5,022,144 and 10,489,096 bytes, x86_64 5,375,288 and 11,523,096 bytes.

**Limits** — Only the documented subsets were tested. Remote repository replies, vendor packages and peers were synthetic. No actual marketplace, vendor CLI, install process, browser, app or device was exercised. Imported roles require a separate P12 route.

**Recovery** — Disable the affected key or quarantine the revision, inspect the prior cached files and roll back offline. Reissue explicit grants after review. Unrelated aliases retain their selections. Restart the coding host to refresh any stale views.

<a id="run-011a"></a>

### RUN-011a · 2026-12-28 · P11 development feedback

Four source tests passed, including the grammar, identical folder and archive digest, hostile paths, bounded extraction, ref ambiguity, synthetic redirects and credential isolation. The first 15 storage regressions passed after moving the downgrade fixtures to schema v7. The focused package build passed strict Clippy. No live repository access, installation or vendor agent was used for these checks.

<a id="run-010"></a>

### RUN-010 · 2026-12-28 · P10 standalone exit

**Passed offline** on Linux x86_64 with Rust 1.97.0, working tree for `P10: Add bounded structured and Rhai workflows with per-step receipts`. Implemented [Native, Code and Hybrid modes](docs/workflows.md), an optional restricted Rhai interpreter, structured transformations, bounded workers, per-step gates, protected service forwarding and SQLite v6 workflow receipts. Native remains the default.

- Locked offline workspace tests passed 74/74 with default features and again with all features, including the published examples. The standalone flow crate also passed with the interpreter omitted. Separate CLI feature configurations, formatting, strict Clippy, Rustdoc and documentation tests passed. The corrected optimized suite passed 24/24 for P10, 64/64 cumulative and 67/67 with stress. The four new scenarios were repeated five times each. See [development feedback](#run-010a).
- A05, A20. Tested malformed and recursive scripts, hidden effects, forbidden input forwarding, denied and expired steps, stale decision IDs, wrong actors, operation, syntax, byte, result and worker limits, cancellation under memory pressure, process termination and recovery. The CLI variants and temporary files verified one approved edit, zero protected reads and no duplicate write after refusal or restart. Both workflow and native origin rules applied. Separate workflow-to-MCP tests made zero calls under default forwarding or a refusal and one after explicit approval. Terminal, credential, job, media, side, MCP, policy, catalog and 336 protocol probes passed.
- B06. [Five interleaved comparison rounds and 11 launches per variant](examples/workflow-comparison.md) used the same task text, inputs and scripted service delays. The Linux binaries measured 13,952,712 bytes for Native, 14,531,400 with structured workflows and 15,384,488 with Rhai. Measured replay readiness medians were 1,444, 1,322 and 1,308 µs, respectively. One read moved the fewest bytes in Native. For filtering, 30,465 Native request bytes fell to 2,391 in structured Code and 2,013 in Rhai Code. The same three simulated lookups took four model requests in Native and two in the batch implementations. The model fixture used no retries.
- A23 and B11. The isolated workflow worker test reached the 60 MiB ordinary allocation ceiling, cancelled in 10,172 µs, released all reservations and ran 50 subsequent cycles with peak 8,932 KiB VmHWM. The B11 matched processes had settled medians of 12,432/12,384/12,396 KiB at 1K/100K/1M messages, peak 12,776 KiB and tracked peak 13,127,158 bytes. All released their leases.
- API 24 Android lean and portable cross-builds with 16 KiB alignment passed. ARMv7 sizes were 3,786,756 and 5,866,436 bytes, ARM64 5,019,224 and 8,211,824 bytes, x86_64 5,372,968 and 8,940,440 bytes. The Android probes did not execute the Linux workflow host or validate Rhai on devices.

**Limits** — Scripted providers and fixed programs cannot establish real model syntax reliability, cost, service latency or phone performance. The restricted language has no ambient file, network or process API. Workflows require the standalone trusted host. No app or device was changed.

**Recovery** — Remove the workflow selection or build without the optional interpreter. Inspect the stored steps, reconcile an uncertain operation at its destination and authorize only the remaining work under a new ID.

<a id="run-010a"></a>

### RUN-010a · 2026-12-28 · P10 development feedback

- The first B06 timing fixture delayed only workflow lookups. The final version uses the same service-delay function in all modes and pins the advertised language per configuration. Discarded the earlier timing comparison. See the [corrected measurements](examples/workflow-comparison.md).

- The initial paired-worker checks found a reserved Rhai function name. The tested surface uses `tool`. The two-edit terminal fixture exposed another parser restriction. The field `"new"` must be quoted. The corrected examples and the malformed-script cases exercise both decisions.
- The first 24-case debug phase suite passed. A separate review identified a policy gap for rules scoped to the workflow origin. The scoped workspace now enforces both the underlying origin and workflow selectors. All 12 terminal cases passed with the interpreter enabled, including the two origin-specific denials and a forced owner exit in each language.
- Source and syntax tree checks, strict allowlisting and process worker slots were added during review. The focused tests passed with and without the interpreter. The first workspace sweep passed 71 tests before adding the published-example check.

<a id="run-009"></a>

### RUN-009 · 2026-12-27 · P09 standalone exit

**Passed offline** on Linux x86_64 with Rust 1.97.0, working tree for `P09: Add live MCP discovery, scoped transports and prefix inspection`. Added an optional [MCP client](docs/mcp-client.md), private HTTP and Linux stdio connections, modern and legacy negotiation, bearer and pre-registered OAuth support, catalog refresh, versioned tool dispatch, resource and prompt grants, portable, eager and client search, and byte-level prefix reports.

- The locked offline workspace passed 63 tests plus documentation targets. Formatting, all-target checks, strict Clippy, Rustdoc, separate CLI feature checks and MCP tests with transports on and off passed. Release simulations passed 26/26 for P09, 60/60 cumulative and 63/63 with stress. The six P09 cases passed 30 additional executions. Verified cleanup, zero external attempts and report privacy. [Development feedback](#run-009a).
- A05, A08, A21, A22. Confirmed stdio, JSON and fragmented SSE, paginated discovery, subscription identity, revision-specific fallback, process loss and credential expiry. The synthetic OAuth client rejected excess scope and wrong issuer without a token request. Reconnection required fresh discovery. Revocation before dispatch sent zero calls. A lost or unsafe write response stayed uncertain. A test paused dispatch until after the approval expiry and confirmed zero uploads. All nine terminal variants passed, including alias denial, live revocation, stale restart and an image converted to a private artifact. File, credential, jobs, media, side, policy, catalog and 336 malformed-input regressions passed.
- B04 and B05. The 1,000-tool case paged four services 32 times, kept the portable model request at 2,237 bytes, and coalesced 100 change notifications into one eight-page refresh. Five interleaved Linux runs observed 14,356 KiB maximum VmHWM for discovery, 12,840 KiB for prefix comparison and 11,876 KiB for live changes. The range for 50 searches was 273–650 µs with a median of 300.5 µs. The 240,000-byte history preserved the portable request across a late Deploy removal and Notes addition. The delayed call made zero Deploy operations and one authorized Notes read. Compared eager, native and portable requests and reported synthetic cache counters separately. No production cache hits were inferred.
- A23 and B11. The updated optimized binary ran 15 matched B11 processes with settled medians of 12,380, 12,308 and 12,176 KiB for 1K, 100K and 1M messages. The maximum Linux process peak was 12,504 KiB. Tracked capacity peaked at 13,127,158 bytes with no outstanding leases on close.
- The Linux CLI measured 11,734,056 bytes without MCP and 13,901,224 bytes with it. The completed-replay median readiness across 11 samples was 1,108 µs, one thread at readiness. The dependency tree confirmed the optional client was absent when disabled. Android API 24 probes linked with 16 KiB alignment. Lean and portable CLI sizes were 3,759,300 and 5,841,364 bytes for ARMv7, 4,965,216 and 8,160,008 for ARM64 and 5,320,552 and 8,882,248 for x86_64. No install or device run.

**Limits** — Scripted peers and fixtures only. The supported schema subset, OAuth restrictions, transport scope and disabled callbacks are listed in the client guide. No vendor login, third-party service, real cache behavior, external process sandbox or device result is claimed.

**Recovery** — Revoke the affected service, then reconnect and review fresh descriptors. For a model with unreliable search, select explicit eager definitions. Reconcile an uncertain effect at the service before any retry.

<a id="run-009a"></a>

### RUN-009a · 2026-12-27 · P09 development feedback

- A bound test initially used 99,999, which failed u16 decoding before limit validation. Separate cases now cover the overflow and the above-limit value 4,097. The final verification repeated the entire optimized release after adding deadline checks at the actual upload boundary and conservative recovery for a filtered write reply.

- Injected-peer tests passed before external transport integration. Checked modern discovery, legacy initialization, authorization and version errors, dynamic grants, repeated cursors, invalid schemas and denial both before and after the upload boundary.
- The first combined debug build after moving program verification failed because the P06 monitor inherited imports from its parent. It now imports its own descriptor flags. The combined build and the six individual debug MCP simulations passed.
- The CLI harness used separate synthetic MCP and model servers. Portable, eager, lazy and Responses client search each made one operation. A denial on the resolved alias and a revocation while waiting for approval each resulted in zero MCP operations. Killing the process after a search result and reopening it without MCP retired the prior authorization without replay.
- The OAuth simulation rejected an issuer mismatch and excess scope without a token exchange. Its one valid, pre-registered client used a loopback callback. Expiry invalidated the pending operation. These are local protocol checks only.

<a id="run-008"></a>

### RUN-008 · 2026-12-27 · P08 standalone exit

**Passed offline** on Linux x86_64 with Rust 1.97.0, working tree for `P08: Add bounded context, scoped memory and volatile side questions`. Implemented [bounded context selection, reviewed memory and /btw](docs/context-cli.md) in the standalone store, tool policy and terminal. Added schema v5 migration, local and reviewed model summaries, opt-in claimable extraction, indexed recall, revision fences and explicit excerpt promotion.

- Locked offline workspace tests (49 passed plus documentation targets), optional-feature CLI tests, the network-only check, all-target checks, formatting, strict Clippy, Rustdoc and release CLI build passed. The optimized suites passed 15/15 for P08, 54/54 cumulative and 57/57 release including stress. Repeated the four P08 scenarios five more times. See [development feedback](#run-008a).
- A09, A10, A21. The scripted model used the ordinary approval gate to propose, recall, correct and forget. Verified evidence, host opt-out, cross-scope denial, expiry, rejection of stale writes and previously disclosed context, duplicate receipts and tombstones. Paired approval runs matched main requests, cursor, pending decision, queue, task, continuation, memory, next request and file effects after normalizing file revisions. The loopback side peer attempted a patch and a memory write. Neither executed. Interruption, quota exhaustion, cancellation, duplicate send, expiry, abrupt terminal exit and deliberate main or fork promotion were exercised. Canary scans covered private files, inspector data, exports and selected context. The alternate request formats have projection tests. The side HTTP peers used Chat Completions and Responses shapes.
- Linux CLI regression tests passed for file turns, hidden credentials, media, supervised jobs, policy, catalog and 336 malformed input probes. The release executable was 11,760,296 bytes. The 11 completed-replay startup samples had a median ready time of 890 µs and one thread at readiness. This synthetic launch check excludes network and project loading.
- A23, B03, B11. Expanded a 60,000-byte diff with 100,000 earlier messages and verified cursor stability. A side attempt refused ordinary pool exhaustion without disk fallback. Each measured long-chat run selected 64 history rows, compacted 32, retrieved 20 hits and made a loopback side request. The 15 fresh processes used identical 3,667-byte main requests and one retry each. Settled Linux RSS medians for 1K, 100K and 1M messages were 11,412, 11,540 and 11,548 KiB. The largest peak was 11,640 KiB and the tracked peak was 13,127,158 bytes. All held leases drained. [Trial table](examples/long-chat.md#p08-standalone-recheck).
- Android API 24 experimental cross-builds linked with 16 KiB alignment. Host and portable CLI sizes were 3,749,524 and 5,862,060 bytes on ARMv7, 4,954,648 and 8,200,768 on ARM64, 5,305,464 and 8,934,792 on x86_64. No package install or device run.

**Limits** — Estimates use serialized bytes and configured prices. Upstream retention and live service behavior remain unverified. Local forgetting invalidates automatic reuse and keeps transcript retention separate. Host opt-out and tombstones were tested locally. No app sync, device integration or memory migration was performed.

**Recovery** — Disable extraction, automatic summaries or the side route independently. Use manual selection and retain owner-approved entries. Export via a schema-compatible build before a database rollback.

<a id="run-008a"></a>

### RUN-008a · 2026-12-27 · P08 development feedback

- A rollback fixture initially left the v5 deletion trigger in its simulated v1 database. Removing the trigger with its tables restored the intended collision and rollback. Both the old rollback test and a v4 upgrade with a 100,000-message history, 60,000-byte approval and recorded refusal passed.
- The first cumulative debug run failed the side preview while the isolated case passed. The earlier history test deliberately sets process pressure. A fresh-process case selector now separates initial state from the pressure test. The latter verifies refusal without a disk fallback. All 15 selected cases passed in debug and optimized runs.
- A recovered-owner test originally interrupted an in-flight attempt before a pending decision had been committed. The store correctly held the attempt for review. Repeating at the actual decision boundary verified interruption, stale owner refusal and no inherited approval. The terminal promotion test initially matched an earlier prompt and stopped before submission. It now synchronizes on the exact outbound authorization prompt. Both main and fork promotions passed.
- The separate terminal test drove an explicit simulated summary and extraction, denied and accepted memory tool proposals, inspected exports and confirmed an opt-in extraction received only completed post-consent user input. No API credentials or live services were used.

<a id="run-007"></a>

### RUN-007 · 2026-12-27 · P07 standalone exit

**Passed offline** on Linux x86_64 with Rust 1.97.0, working tree for `P07: Add bounded media tools and recoverable image requests`. Implemented [local image import, preview, transforms, masks, generation, editing and independent vision](docs/media.md). Added explicit image-profile selection, one-use consent, protected binary transfers, durable billing records and recovery by provider job ID.

- Locked offline workspace tests (37 passed plus documentation targets), CLI tests with optional features disabled, release builds with and without media, formatting, Clippy and Rustdoc passed. The optimized seed 37 suites passed 21/21 for P07, 50/50 for all and 53/53 in release with stress. Cleanup and zero external attempts were verified from the reports. Repeated the six P07 cases five additional times. The [earlier development feedback](#run-007a) records the fixed decoder slot issue.
- A07, A14, A17, A22. Verified JPEG orientation and metadata removal, stale artifact integrity, corrupt and oversized files, alpha and geometry enforcement, PNG ingestion, crop, cover, thumbnail, session ownership, billing scope, model selection, generation, multipart edit, vision, hosted and Gemini shapes and bounded partial previews. Cancellation and disconnection after synthetic billing each preserved the first receipt. Each recovery made one generation and one status lookup with one simulated charge. The CLI media harness confirmed denial, approval, handle-only model results, no project write, refused overwrite and duplicate submission. Prior terminal, synthetic credential and supervised job scenarios passed.
- A23, B07, B11. The isolated image helper handled 96 samples plus a 4096 × 4096 input sampled into a 64 × 64 preview, refused the full decoded frame, released media reservations, reclaimed 21,447 bytes and peaked at 9,412 KiB. Long-history settled RSS medians were 9,204/9,328/9,180 KiB and peak was 9,512 KiB. Enabling media changed the Linux release executable from 9,970,568 to 10,769,512 bytes. The optional feature removed both codec crates when disabled.
- Six cross-builds linked with 16 KiB alignment. Android lean/portable executables were 3,473,356/5,371,292 bytes on ARMv7, 4,515,240/7,435,416 on ARM64 and 4,795,640/8,068,600 on x86_64. No install or device run.

**Limits** — Only synthetic image data and scripted HTTP peers were used. Provider quality, real billing, remote cancellation and mobile performance remain unconfirmed. Only the documented static PNG and JPEG subset is accepted. Visible pixel content needs manual privacy review.

**Recovery** — Disable the affected media profile and keep its artifacts and receipts. Poll a supported existing job only after review. Never regenerate an uncertain submission automatically.

<a id="run-007a"></a>

### RUN-007A · 2026-12-27 · P07 image checks

A parallel JPEG/PNG test exposed an independent host being denied a decoder slot held by another test. Admission now uses the shared host pool, with contention and independent-pool tests. The four media library cases passed. In `python3 sim/media_terminal.py` the text peer requested one separate image action. A refusal made zero image submissions. Approval made one submission and returned only a handle. The standalone case recovered a billed interrupted operation by status from a fresh process without regenerating. The fixture and every destination were synthetic.

<a id="run-006"></a>

### RUN-006 · 2026-12-27 · P06 standalone exit

**Passed offline** on Linux x86_64 with Rust 1.97.0, working tree for `P06: Enforce hook policy and supervise approved Linux jobs`. Added an [owner policy](docs/policy-guide.md), dry runs, exact approval and rewrite checks, scoped job control, Git argument validation, workspace locks, private exit receipts and revision-checked checkpoint restoration.

- Offline release build, 33 workspace tests, documentation tests, the job-disabled CLI configuration, formatting, all-target Clippy and Rustdoc passed. Seed 37 optimized runs passed 20/20 in P06, 44/44 in all and 47/47 with stress. All cases cleaned up and reported zero external service attempts. Signed-in providers and third-party agents were never used.
- A05–A07 and A17. [RUN-006A](#run-006a) records the pre-launch decision tests. Ten additional policy CLI previews confirmed zero dispatches. `python3 sim/jobs.py` matched the reviewed rewrite to the actual helper, checked the durable receipt and verified a replacement executable with an identical digest but another inode could not run. Typed Git argv tests rejected unsupported operations and paths. Denying restore preserved the current file. A separately approved restore retained a later manual edit. A stale revision was blocked.
- A21 and B09. Nine supervised helper starts returned to the initial 4 descriptors and 1 thread, covering cancellation, timeout, bounded overflow and repeated releases. Replay of a missing finish receipt returned Unknown. Another actor could neither read nor cancel. The terminal, split-credential, hook and export checks passed. The long-history rerun peaked at 9,260 KiB with settled medians of 8,964/8,904/9,036 KiB.
- All six Android probes linked after limiting a Linux-only helper to its target. The lean/portable executable sizes were 3,470,268/4,883,052 bytes on ARMv7, 4,512,208/6,721,720 bytes on ARM64 and 4,790,968/7,262,120 bytes on x86_64. All measured ELF LOAD segments had 16 KiB alignment.

**Limits** — Linux direct execution was exercised only with the harness-owned helper. Real Git, sandbox enforcement and physical Android remain unverified. A trusted executable can access the account outside mediated checks. Raw shell syntax, PTYs, external hooks and independent network tools remain unavailable on this host.

**Recovery** — Omit the policy or build without jobs. Retain journals and inspect uncertain exits before doing more work.

<a id="run-006a"></a>

### RUN-006A · 2026-12-27 · P06 interim safety checks

Before any production program-launch implementation, the two Rust simulator cases `recording-executor` and `hook-policy` passed with zero launches. Malformed or denied operations never reached the recorder. Exactly one approved synthetic operation did. The trusted process path then passed nine harness-owned launches in `job-lifetime`, including timeout, cancellation, output overflow, owner isolation, a lost receipt, and writer exclusion. Ten separate release-binary runs (seeds 41 through 50) repeated 90 launches with unchanged descriptor and thread counts and median case time 300,350.5 µs. No real shell, local repository Git action, third-party agent, network hook or external provider was exercised by the job tests. The capability probe checked prerequisites only.

<a id="run-005"></a>

### RUN-005 · 2026-12-27 · P05 standalone exit

**Passed offline** on Linux x86_64 with Rust 1.97.0, working tree for `P05: Add provider dialects, scoped request editing and offline catalog updates`. Added a [provider editor and guide](docs/provider-guide.md), scoped authentication, price and recovery settings, seven wire dialects, volatile continuation handling, private inspector retention and a versioned local catalog.

- Release build, 32 workspace tests, documentation tests, four network-disabled CLI tests, formatting, all-target Clippy and Rustdoc with warnings denied passed. Optimized seed 37 suites passed 20/20 in P05, 40/40 in all and 43/43 in release after the [development corrections](#run-005a). All reports recorded cleanup and zero attempted external service access. No real credentials or charges. Loopback peers were isolated by destination and synthetic host data, without a network namespace.
- A02–A04, A22. Twelve independent request/response pairs across seven [dialects](sim/cases/dialects.json), 77 local HTTP submissions and three [continuation groups](sim/cases/continuations.json) exercised streaming, cancellation, incomplete calls, errors, gzip and limits. Verified policy precedence, bounded retry decisions, usage subtotals, model aliases, conflicting auth and origin binding. The fixed Bedrock signature matched an independently calculated HMAC fixture. The eight terminal scenarios passed, including read, patch, reattach and recovery through five tool-capable formats. The release decoder survived 336 malformed and mutated probes, seed 37. No rejected mutation emitted a success event.
- A19 and B04. The [33,814-byte index](providers/catalog/index.tsv) matched all 338 ledger IDs, with 327 partial candidate mappings, 9 blocked and 2 pending. The [additional list](providers/catalog/plugins.tsv) tracks 18 gateways or account routes independently. A local release run measured 177 µs for a search and 12,858 µs for the inventory checks. From 1,000 synthetic tools the builder included only 10 selected schemas, producing 1,605 bytes in 2,020 µs including registration. Catalog CLI tests covered review, trusted digest, stale revision, pinning and rollback.
- A21, A23, B11. A hidden synthetic credential and split echo were absent from terminal output, the private state files, traces and exports. Verified quota eviction, purge, no fork inheritance and refusal to another actor. The 15-process history rerun peaked at 9,008 KiB, with settled medians of 8,892/8,816/8,844 KiB. Linux default release size was 9,320,360 bytes. The six additional Android API 24 cross-builds linked with 16 KiB ELF segment alignment. Lean and portable sizes were 3,457,764/4,875,980 bytes for ARMv7, 4,488,488/6,699,936 for ARM64 and 4,763,592/7,237,368 for x86_64.

**Limits** — All provider evidence is simulated. Account onboarding, external subscription flows, actual model quality, production prices, managed OAuth renewal and devices are unconfirmed. Catalog row counts measure metadata. Unsupported API families remain classified in the ledger. The SQLite migration adds catalog and trace tables.

**Recovery** — Roll back a bad catalog pointer, keep manual profiles, disable the failed adapter and purge private inspection records independently. Never reuse an old credential on a new destination.

<a id="run-005a"></a>

### RUN-005A · 2026-12-27 · P05 development feedback

The initial single-response fixtures passed. A separate terminal replay using two consecutive Gemini calls without upstream IDs exposed a duplicate synthetic ID. The decoder now derives a local ordinal from completed call pairs. The generated identifier stays outside Gemini requests. All eight terminal scenarios passed after the fix. The hidden synthetic credential test also passed when run against the default network-enabled debug binary. An earlier invocation used the network-disabled build, which rejected the command before prompting. CLI catalog import and rollback passed with a separate private directory. These observations are offline only.

<a id="run-004"></a>

### RUN-004 · 2026-12-27 · P04 standalone exit

**Passed offline** on Linux x86_64 with Rust 1.97.0, working tree for `P04: Persist recoverable sessions and bound long-chat memory`. Added a Rust SQLite store, private range-addressed artifacts, pinned profiles, bounded history, queue receipts, restart reconciliation and [CLI controls](docs/cli.md). Reviewed M1–M6 and froze the [portable v1 envelope](docs/wire-v1.md).

- Locked offline workspace tests (22 passed plus documentation targets), network-disabled CLI tests (2 passed), default and lean release builds, formatting, Clippy and warning-free Rust documentation passed. The optimized simulator passed 23/23 for P04 and 36/36 cumulatively with stress, seed 37 and revision 1 fixtures. Cleanup succeeded with zero external attempts reported. Only disposable state, numeric loopback peers and harness-owned processes were used. No network namespace.
- A01, A02, A17, A22, B10. Four terminal paths exercised a confirmed write, denial, withheld disclosure and a lost response. Inspect, reopen, fork, export and deletion ran on a fresh private project. A separate process exited at 14 different queue, dispatch, streaming, approval, journal and completion points. Duplicate delivery returned the same receipt after a generation change. No effect was repeated. SQLite page exhaustion produced no partial receipt. A failed schema upgrade rolled back, a future schema refused writes and a damaged derived index was rebuilt. A 12-second cooldown reopened after 5 seconds with 7 seconds left and its original attempt allowance.
- A23, B02, B03, B11. All three CLI presets matched the documented settings. Retaining event pages depleted their window share and dropping pages released it. Two contenders for the last reservation had one winner. Control capacity remained available through pressure. A slow viewer recovered 1,048,576 bytes from 8,192 frames, 70 events, plus a separately checked 900,000-byte SSE event. The history test traversed 100K messages, forked and exported them. The oversized test used 768 MiB temporary disk allowance and checked first, middle and last ranges in 100 MiB and 500 MiB artifacts, with a 7,372 KiB process peak. The [15-run Linux comparison](examples/long-chat.md#evidence-to-retain) supersedes [RUN-004A](#run-004a). Peak RSS was at most 8,300 KiB, medians of settled RSS were 3,932, 3,900 and 3,836 KiB. Tracked peak was 12,334,020 bytes. No positive 10-to-100 cycle growth was observed. Side questions and child pressure are subsequent feature gates.
- B01. Linux release executables were 4,035,112 bytes without default features and 8,251,848 bytes with native HTTP and workspace tools. Cargo normal dependency counts after excluding local packages and deduplicating versions were 11 for the engine, 41 for the lean CLI and 73 for the default CLI. The 33 interleaved replay launches in `python3 sim/baseline.py` showed one thread and no children at readiness, median 890/826/746 µs for empty/completed/cancelled inputs and 3,240–3,772 KiB high-water memory at readiness. Filesystem caches were warm.
- `bash sim/android-probe.sh` used installed Rust sources, the experimental build-std path and NDK 27.1.12297006 at API 24. Network-disabled versus portable HTTP executable sizes were 2,930,804/4,276,444 bytes for ARMv7, 3,699,976/5,815,080 for ARM64 and 3,865,112/6,234,328 for x86_64. All 24 ELF LOAD segments had 16 KiB alignment. Host transport and cursor simulation delivered 8 events in 1,870 bytes and rejected stale and misordered replies. The smaller build omits native HTTP. Kotlin transport performance and APK size remain unmeasured.

**Limits** — Linux is the measured runtime. Android evidence is compile-only. No live API, device, app ABI or linked host was exercised. Host limits cover tracked allocations and reservations, with process RSS measured separately.

**Recovery** — Keep the private store and checkpoint directory, inspect uncertain effects before resolving them and export with a compatible binary before downgrading. Disable native networking independently.

<a id="run-004a"></a>

### RUN-004A · 2026-12-27 · P04 interim Linux observations

**Partial evidence** on the P04 working tree, Linux x86_64, Rust 1.97.0. The first `cargo sim case long-chat` failed when trial setup copied a database without its referenced tool detail file. Copying the fixture artifact fixed setup. The next 15 fresh engine processes passed. Preliminary median settled RSS was 3,500, 3,396 and 3,884 KiB for 1K, 100K and 1M messages respectively. The highest measured VmHWM was 8,104 KiB. This run predates subsequent changes to event-page accounting. Use final measurements for the phase exit.

The slow-viewer check initially omitted the final decoder batch when counting a non-newline-terminated event. With that batch counted, the 900,000-byte event and the 1 MiB fragmented text workload passed. A separate 14-point helper process termination sweep passed. `python3 sim/terminal.py` exercised three terminal paths and reopened history with no external network access. A retained-page regression test and a durable queue duplicate after a generation change are now included in the 22 passing workspace tests. Final cumulative and cross-build checks are recorded separately when complete.

<a id="run-003"></a>

### RUN-003 · 2026-12-27 · P03 standalone exit

**Passed offline** on Linux x86_64 with Rust 1.97.0, working tree for `P03: Guard Linux workspace reads and journal approved patches`. Added a Linux workspace adapter, bounded file tools, exact diff approval and a private preimage and result journal. The CLI now supports [coding turns](docs/cli.md#review-a-coding-turn-on-linux).

- Workspace and documentation tests passed (15 tests), locked offline debug and release builds, formatting and all-target Clippy with warnings denied passed. A new BOM/CRLF test caught incorrect newline detection. The corrected case, mixed line endings, overlapping matches and missing final newline passed.
- Seed 37, fixture revision 1. `cargo sim phase P03` passed 19/19 and `cargo sim release` 23/23. A05–A07 covered the exact approved byte change, refusal, withheld result, stale and revoked approval, overlapping edits, protected paths and content, symlink swap, hard links, unsupported commands, secret exclusions and read-only fallback. Checked the actual file and checkpoint. The P03 portion of A23 rejected a sparse 100 MiB file and a 40,000-byte single line under the preview ceiling.
- File subset of A17. `edit-journal` returned injected errors before and after intent, after staging, after exchange, before receipt and after receipt. Three pre-exchange cases kept the original. Three post-exchange cases preserved the new file and returned uncertainty. Only the final case had a published result. These were fault callbacks, not process death.
- `python3 sim/terminal.py` passed the isolated real CLI approval, denial and withheld-disclosure paths with 3, 3 and 1 loopback HTTP requests. No external service, real account or vendor tool. No network namespace.

**Limits** — Linux local files only. No guarantee against a malicious process running under the same identity or unseen unsaved buffers. Full restart, pooled budgeting and long-history measurements belong to P04.

**Recovery** — Omit the private directory to keep edits disabled. Preserve journal files for reconciliation and never repeat an uncertain change.

<a id="design-002"></a>

### DESIGN-002 · 2026-12-27 · P00 design addendum for D07

**Design review complete.** The [memory plan](docs/16-memory-budget.md) addresses long histories, oversized individual entries, concurrent jobs, adjustable limits, disk pressure and independent process measurements. The 64 MiB Balanced pool includes a 4 MiB control reserve. Category limits overlap and do not allocate memory at startup.

Reviewed the P01–P02 [volatile store](engine/src/store.rs), [event framing](contract/src/lib.rs), [request construction](providers/src/plan.rs) and [decoder](providers/src/chat.rs). Existing item and encoded byte checks provide starting limits. They cannot establish resident memory usage as history grows. The plan preserves the current v1 ceilings, bounds new allocations and requires disk-backed history with separate detail retrieval.

**Pending** — M1–M6, A23 and B11 are future implementation and evidence items. [The stress plan](examples/long-chat.md) defines the comparison and the unfilled results table. No performance claim or offline pass was added. The source review used no live data, build or test execution.

<a id="run-002"></a>

### RUN-002 · 2026-12-27 · P02 standalone exit

**Passed offline** on Linux x86_64 with Rust 1.97.0, working tree for `P02: Add Chat Completions previews, streaming and bounded recovery`. Added the profile editor, portable request plan and decoder, destination-scoped bearer injection, single-attempt native client and interactive controls. CLI instructions are in [the guide](docs/cli.md).

- Rust workspace tests passed (13 plus documentation targets), including two CLI tests repeated without default features. Locked offline release build (3,619,752-byte CLI), formatting check, workspace Clippy with warnings denied and staged whitespace check passed. SSE fixtures explicitly keep the final framing newline.
- Seed 37, fixture revision 1. `cargo sim phase P02` passed 10/10 and `cargo sim release` 14/14. A02–A04 and A07 covered raw blank JSON, coding changes, stale grants and credentials, malformed input, all 882 single split positions across JSON and SSE, interleaved calls, duplicate usage and split secrets. The three-step HTTP turn observed three usage settlements, one simulated read and one separately approved in-memory edit.
- A22. The HTTP peer checked 12 single submissions including denial, redirect, disconnect, malformed response, oversize, cancellation and a stalled heartbeat. Only ephemeral numeric loopback was used. A handshake added in review records possible delivery before the first write. The virtual policy harness observed starts at 0, 1,000 and 3,000 ms or a single start with zero retries, respected a 12,000 ms server wait and refused a 75,000 ms hint under a 60,000 ms budget. It checked stage deadlines, jitter, cancellation, synthetic refresh permission, receipt lookup and replay eligibility. External attempts and real spend were zero. No OS network namespace was used.

**Limits** — Simulations establish local behavior only. No vendor acceptance, live TLS, credential refresh service or billing was tested. This bearer route has no provider-specific safe replay agreement. The first file effects remain synthetic.

**Recovery** — Build the CLI without default features to disable network dispatch and retain offline inspection.

<a id="run-001"></a>

### RUN-001 · 2026-12-27 · P01 standalone exit

**Passed offline** on Linux x86_64 with Rust 1.97.0, working tree for `P01: Build portable session contracts and deterministic offline replay`. The workspace now includes the v1 wire contract, serialized session engine, bounded in-memory history, replay CLI and separate development simulator.

- `cargo fmt --all --check`, locked offline release build, workspace tests (5 passed and documentation targets passed), and workspace Clippy across all targets with warnings denied passed. An initially accepted extra command field now fails strict decoding. A single-element loop warning was corrected.
- Fixture revision 1, seed 37. `cargo sim` passed 5/5, `cargo sim phase P01` 8/8 and `cargo sim release` 9/9 including stress. Missing case and unimplemented phase selectors returned failure. Reports and schedules regenerate under `target/sim`. No external transport or real spend. Temporary roots and synthetic services were used without an OS network namespace.
- A01 in memory. First turn had 3 requests, 1 read and 1 approved synthetic edit. Refusal and cancellation made no change. A duplicate received the original volatile receipt, with one acceptance and one terminal outcome. Stale decisions, late completion and a deliberately wrong result ID were rejected. Every case compared two seeded runs. A slow reader recovered all events from one wakeup. The stress case replayed 8,192 text frames of 128 bytes with 8,199 events in total per run.
- B01 start. `python3 sim/baseline.py` launched the 747,256-byte stripped release binary 11 times per variant, interleaved with warm filesystem caches. Median readiness for empty, complete and cancelled inputs was 568, 581 and 613 µs respectively (combined range 454–905 µs). One process per launch, one thread and no children at ready. CLI VmHWM at ready ranged 2,448–2,548 KiB. Full wait4 peaks of 13,868–13,996 KiB include the launcher's pre-exec footprint. Raw local samples in `target/b01.json`. Empty EOF was rejected and both replay outcomes were checked.

**Limits** — P01 uses volatile receipts and simulated tools. Durable queue release, wire compatibility and device performance remain unverified.

**Recovery** — Use the passive replay CLI. It cannot run a tool or contact a service.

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

Use the [A01–A23 acceptance cases](docs/12-acceptance.md#acceptance-scenarios) and [B01–B11 workloads](docs/12-acceptance.md#workload-set) where applicable. A simulated provider and a real account should have distinct records. Never count a missing required case as a pass. For an exit review name the specific delivered scope and link the supporting records.
