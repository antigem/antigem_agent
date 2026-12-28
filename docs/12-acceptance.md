# 12 · Performance, reliability and release evidence

[Overview](../README.md) · [Phases](../ROADMAP.md) · [Offline testing](14-offline-testing.md) · [Scenario recipes](../examples/offline-scenarios.md)

**All numbers below are hypotheses or sample workloads. See [evidence](../evidence.md) for actual measurements.** “Zero cost” is a design constraint for avoiding unnecessary work. A permission check, a larger binary or an extra request has a cost. Measure each one. A faster run that skipped a required check or changed the answer is a failed comparison.

See the [standalone Linux review](release.md) and [evidence by workload](releases/acceptance.md).

## P00 baseline

The baseline is a reproducible comparison plan. Record actual measurements under [evidence](../evidence.md) only once an implementation and authorized measurement environment exist.

| Reference | Fixed input and comparison | First evidence |
| --- | --- | --- |
| Desktop replay | The first P01 CLI with empty startup, one in-memory scripted turn and a cancelled turn. Use the same compiled feature set, deterministic event script, clock inputs and seed on candidate revisions. Measure real elapsed time separately from virtual deadlines. | P01 records the first revision, target, build profile, ready time, peak memory, thread count and process starts. |
| Durable agent | The first P04 CLI with [the two-file fixture](../examples/first-turn.md), approved and refused variants, three synthetic model responses on success, private SQLite and a reopen. Pair runs with optional modules compiled out, present but off, then enabled individually. | P04 records startup, retained memory, file effects, total bytes, request count, persisted storage, replay time and recovery. |
| Embedded Android | Compare the same app revision without the Rust integration, with the library packaged but unopened, then with a minimal API turn active. Keep ABI, release settings, host and fixture matched. Separate package, first-load, idle and active deltas. | P04 records feasibility only. P14 and P20 require actual device results before claiming support or performance. |

**Minimum ARM32 scope.** The direct path must support the OpenAI-compatible text route, streamed results, explicit cancellation, scoped credential handles, request preview, policy checks, approved Android file reads and revision-safe edits where the host permits them, Rust SQLite history, paging and recovery. It must work without Termux, Linux, Go, a local coding CLI or a model download. Keep a visible read-only fallback when a storage provider cannot guarantee a safe write.

**Optional build features.** Allow independent exclusion of external-process and terminal support, ACP roles, external MCP transports, Rhai, package runtimes, cloud-specific SDKs, extra provider codecs, media generation, indexing, background extraction and trace exporters. Keep the simulator and synthetic peers out of release artifacts. Never compile away consent, redaction, host binding or the integrity checks on writes. Reintroduce extras by measured cost on each ABI. Exclusion from the minimal comparison does not remove a platform or feature from the roadmap.

**Evidence gaps at P00.** No physical device or platform measurements have been supplied. Record ARM32 on a constrained phone of roughly 2 GB RAM, ARM64 on current hardware, the oldest supported Android API and the separate x86_64 build independently. Windows, macOS, Linux, Termux, chroot, linked PC and headless server runs also remain unmeasured. A missing device is an evidence gap, never a pass. Do not substitute emulator, desktop or virtual-host numbers for physical phone results.

## Evidence without a provider account

Use the [offline runner](14-offline-testing.md) for all applicable automated acceptance cases from P01 onward. Scope each case to the implemented surface and add the remaining paths when those features land. A P03 permission test can cover direct file operations before workflows or MCP exist. At P20 a feature claim requires all relevant variants. The table separates the expected evidence from follow-up measurements.

| Cases | Required offline coverage | Separate evidence |
| --- | --- | --- |
| A01–A04, A19, A22 | Scripted transport, independent dialect fixtures, queue receipts, synthetic credentials, frozen catalogs and virtual retry clocks | Live provider acceptance and actual account behavior |
| A05–A07, A13, A20–A21 | Real policy pipeline, disposable files, recording executor, sample packages, bounded scripts and privacy canaries | Platform isolation and any external runtime guarantees |
| A08–A10, A14 | Scripted MCP refresh, memory and side requests, image bytes and fake billing | Production cache behavior, generated image quality and provider retention |
| A11–A12, A15–A16 | Synthetic providers, native peers, ACP in both directions, MCP callers and independently checked delivery cursors | Vendor CLI interoperability and real permissions on each host |
| A17–A18 | Durable restart, simulated host lifecycle, transport loss and owner change | Real operating-system process death, linked devices, packaging and native ABI behavior |
| A23 | Shared byte reservations, bounded pages, oversized artifacts, pressure and recovery in the [long-chat cases](../examples/long-chat.md) | Physical device pressure and external runtime behavior |
| B01–B11 | Local resource measurements with fixed synthetic input and real clocks where the target is available | Target hardware, battery, actual network latency and vendor-reported cache or spend |

For a scripted model, B06 establishes handling of the supplied scripts and results. Actual model-generated script reliability needs a separate model evaluation. Physical device checks can use the same synthetic provider without any API key.

## Resource budgets

Use [Balanced](16-memory-budget.md#presets-and-measurable-goals) for normal operation. The smaller ordinary text and idle targets below are optimization goals. B11 separately limits the measured long-chat workload and checks growth with history length. The Compact fixture is an explicit low-memory option.

| Measure | First target or decision rule | Method |
| --- | --- | --- |
| Minimal Android library | 2–5 MiB per ARM ABI, aspirational | Record stripped binary, compressed download, installed delta, ABI, allocator, symbols and every additional native dependency. Report optional modules and catalogs separately and combined. |
| Android startup attributable to engine | Under 100 ms median for a local ready state on target hardware | Time from first explicit open through library load, store open, profile resolution and ready event. Separate fresh migration, model wait and app cold startup. |
| Incremental idle memory | Under 10 MiB | Matched app without engine vs loaded, settled, no active turn. Record PSS, native and managed heap, allocator retention, thread stacks and child processes. |
| Active API session | Target 15–30 MiB incremental for a defined text workload | Measure peak and steady state separately. Do not hide images, tool output, SQLite cache or additional child usage by redefining “active”. |
| Balanced long chat | 64 MiB shared tracked ceiling including 4 MiB reserved. Standalone text workload below 128 MiB peak and at most 64 MiB settled. | B11 compares identical active content across 1K, 100K and 1M messages. Measure process memory independently from the allocator budget. |
| Feature disabled | No extra processes, periodic scans, outbound requests, model calls or persistent workers attributable to it | Compare compiled out, compiled in but off, initialized and active. Check wakeups, allocation sites, bytes and size difference. |
| Basic enabled tools | No new OS process for native read, search, patch preview, declarative rule, embedded memory or API child | Count launches, wall time, CPU, allocations and thread count. Show exceptions such as shell, external MCP, ACP and native CLI. |
| Streaming | Start with 32–50 ms visible batching, around 500 ms partial text checkpoints | Immediate delivery for first visible content and durable writes for submissions, approvals, effects and terminal status. Tune against frame jank, I/O and process-death loss. |
| History | Newest 30–50 messages initially | Time to first usable content should depend on the loaded window. Demonstrate bounded steady-state memory while paging and trimming. |
| Provider catalog | No full public JSON parsing at startup | Record compressed index, first search, per-provider shard load, offline fallback, refresh peak and invalid-row recovery. |

Measure the minimum shell-free API build, normal embedded build, full CLI and each optional module increment. Compare code generation options, size-oriented versus speed-oriented optimization, LTO and dependency features against the same task suite. A build with different panic handling has a different failure model. Keep cancellation, validation, transport security and data checks enabled in production. Verify ARM32 address-space pressure and large-buffer arithmetic. Report any target revision alongside the observed tradeoff.

## Suggested bounded starting values

These are initial guardrails for fixture design. Choose final values with real devices and the user. Allow smaller per-profile budgets and explicit increases within host limits.

| Resource | Constrained fixture | Ordinary fixture | Overflow behavior |
| --- | ---: | ---: | --- |
| Simultaneous API children | 1 | 2 | Park in order without retaining unnecessary contexts |
| Parallel read tools | 2 | 4 | Queue behind a cancellation-aware permit |
| Tool preview returned to the model | 8 KiB | 32 KiB | Excerpt with line/byte range and scoped handle |
| Unparsed arguments per call | 128 KiB | 128 KiB | Respect the current provider decoder and envelope ceilings. Structured error, no execution. |
| Pending display deltas | 128 KiB | 512 KiB | Coalesce to snapshot and resume from cursor |
| Detailed trace per scope | Off by default | 32 MiB example with 24-hour expiry when enabled | Evict old trace content, preserve required receipts, display a gap |
| Workflow intermediate data | 1 MiB | 4 MiB | Stop safely, preserve confirmed effects |
| Initial memory index | 4 entries | 8 entries | Search on demand |
| Full chat screen | 30 items | 50 items | Page older entries and trim on return |

A preview limit does not authorize persisting infinite output. Impose a separate artifact quota, per-result ceiling, stream byte and time limits, concurrency permits and a disk low-water policy. Prefer local incremental parsing and bounded memory. Report required full payloads for massive requests and provider replays. Reducing the UI window cannot reduce provider history cost on its own.

## Performance experiment design

1. Establish matched revisions, device/OS, ABI, memory class, build profile, host, input, database size, cold/warm state, network, model, endpoint, temperature and battery state. Use synthetic fixtures with no real credentials. Separate local deterministic measurements from explicitly authorized live API runs.
2. Compare compiled-out baseline, feature off, feature enabled but idle and feature active. Interleave reference and candidate. Start with at least five pairs for short operations, record raw samples, median and range, then increase when noisy. Use enough samples for tail percentiles. Never infer p99 from five launches. Treat results within noise as inconclusive.
3. Include a 2 GB ARM phone where available, another current ARM64 device, oldest supported Android environment, separate x86_64 build and desktop targets. Prefer physical devices. Emulation cannot establish phone performance. Apply [AntiGem Android evidence rules](../../antiGem/docs/multiplatform_guide/ANDROID.md) when the app is involved.
4. Attribute costs to the Rust library, Kotlin host, bridge, SQLite, provider traffic, shell, server and external agents separately. Also report total user-visible cost. Sample launch, 5, 15 and 30 minutes, post-close and idle. Observe thermal throttling, wakeups, retained memory and abandoned processes.
5. Measure local and end-to-end time to first visible token, full task completion, model requests, input/cache/output usage, tool bytes, actual spend, correctness and retries. Compare against the same endpoint and permissions where meaningful. Keep hosted CLI performance and unknown model prompts in a separate cohort.

### Workload set

| ID | Exercise | Evidence and failure conditions |
| --- | --- | --- |
| B01 | Cold load, warm reopen, never-opened feature, no network | Resource costs above. No silent worker before selection. |
| B02 | Stream 1 MiB with small fragmented text events, one very large event, slow UI and cancellation | Bounded queue, no lost first or last text, responsive stop and no stale updates. |
| B03 | Open 100,000-message fixture, scroll, expand a large diff, switch ten chats | Stable cursor, no full-history deserialization, bounded retained heap. |
| B04 | Catalog search across the research scale and 1,000 synthetic tools on multiple services | Time to first result, calls needed, bytes in model request, no disabled discovery. |
| B05 | Stable 80K-token eligible history, add, remove, disable, refresh burst, reconnect, compact | First changed segment, projected bytes, actual cached input if reported, extra model turns, revoked call blocked. |
| B06 | Native vs Hybrid vs Code on simple, data-heavy and failure tasks | Exact expected result, script reliability, approved effects, number of round trips, peak memory and total charges. |
| B07 | Many images, huge dimensions, partial generation, cancellation and background resume | No full-size decode for preview, no retained base64 history, charge reconciliation. |
| B08 | Two children, overlapping edits, side question and provider rate limit | Conflict and priority handling, no unauthorized sharing, main session unchanged by side question. |
| B09 | Repeated start, approval wait, background, reattach, release and provider switch | Thread, process and connection leaks, power cost, terminal delivery, lease regeneration. |
| B10 | Storage near quota, interrupted update or migration, corrupted optional index | Prior data recoverable, no unsafe effects, rebuild limited to derived data. |
| B11 | [Long-chat comparison](../examples/long-chat.md) across history sizes and 100 switching cycles | Record real peak, settled footprint and retained growth. At most 8 MiB median settled growth versus 1K. Do not reduce the active task to achieve a pass. |

## Acceptance scenarios

Each phase must leave evidence for its named cases, including a negative path. Record the [result status and evidence type](14-offline-testing.md#results-and-release-policy) and a reproducible fixture ID. This list is a future test charter. It grants no permission to execute commands, install software, access accounts or spend money.

| ID | Scenario | Pass condition |
| --- | --- | --- |
| A01 | One send delivered twice and a late terminal event | One durable receipt, one accepted turn and one queue release. |
| A02 | Arbitrary stream splits, malformed tool JSON, repeated usage, disconnect after send | No draft executes, one accounting result and explicit uncertain delivery. |
| A03 | Blank profile, conflicting sources, missing include and prompt edit | Exact expected provider body, no hidden additions, visible errors and revision change. |
| A04 | Custom endpoint replaces catalog URL, redirects, conflicting headers, expired credential | No unauthorized destination receives a credential. Preview equals submitted application content modulo documented transport injection. |
| A05 | Denied tool reached directly, via alias, workflow, MCP, child and hook | Every mediated route enforces denial. External exceptions are blocked or explicitly labeled. |
| A06 | Unsafe target, symlink swap, changed patch base, dangerous rewrite, expired approval | No unintended change. Show a narrower action and require new review where appropriate. |
| A07 | Synthetic secrets in fragmented outputs, errors, project files, references, hooks and media metadata | No forbidden sink receives a canary. Uninspectable content is excluded under strict policy. |
| A08 | Dynamic MCP list, stale pagination, removal during stream, auth replacement, server crash | Identity and revision checks work. Consecutive portable requests retain the expected stable prefix. |
| A09 | Model proposes memory, user edits, deletes and syncs offline | One scoped entry with provenance. No resurrection from old summaries or duplicate legacy ingestion. |
| A10 | /btw during generation and approval, close and restart | No side content in any durable sink or later main request. Tool request from side model cannot execute. |
| A11 | Simultaneous children, locked model unavailable, cycle, unsafe remote delegation and cancellation | Exact binding or refusal, bounded task tree and no secret transfer. |
| A12 | Quota interruption, change agent and resume original | Preview fits, new user request intact, consent recorded, cursor-based transfer or explicit fresh session. |
| A13 | Plugin marketplace conflict, untrusted command, moving branch and rollback | No activation during inspection. Revoke changed grants and keep old version recoverable. |
| A14 | Native image input, edit, unsupported model and paid hosted tool | Correct route, artifact ownership and approval before irreversible billing. |
| A15 | ACP v1 client/agent role matrix with extensions on/off, refused permission and late events | Schema-specific fixtures pass per claimed capability. Unknown extensions confer no authority. |
| A16 | MCP external delegation, lost response, independent client and failed remote save | Scoped child handle, no duplicate spawn, no cross-client read or local fallback. |
| A17 | Fault immediately before/after every effect and durable write | Confirm success once or present unresolved work. Never replay uncertain writes automatically. |
| A18 | Android restore, ABI mismatch, revoked URI, lost linked host, profile rename, offline Local | Correct owner, new engine gracefully unavailable, unrelated chats and offline behavior unchanged. |
| A19 | Catalog upgrade changes endpoint, old codec or model list | Last good route remains pinned, newly unsafe origin held for review, unsupported fields visible. |
| A20 | Script resource limit, blocked nested effect and retry after partial completion | Worker terminates within defined supervision limits. No repeated successful write. |
| A21 | First-party versus third-party trace and deletion request | Redaction, restricted export, bounded retention and explicit upstream limits. |
| A22 | [Configurable API timeouts and retries](../examples/offline-scenarios.md#api-recovery) | Correct deadline, retry count, backoff, cancellation, recovery and budget behavior. No unapproved repeat effects or hidden resends. |
| A23 | [Shared memory pressure and oversized entries](../examples/long-chat.md) | Simultaneous reservations, user limits, overflow, cancellation and recovery preserve the budget, durable records, privacy and terminal events. |

Maintain a release record per target with revision, build features, dependency versions, supported commands, source and fixture revisions, evidence location, failures, risks and rollback. A regression outside reference variation, a duplicate destructive action, a privacy violation, an unsupported platform silently claiming support or an unexplained cost blocks that feature’s release. Preserve unrelated functioning paths. Do not infer device parity from a desktop test.
