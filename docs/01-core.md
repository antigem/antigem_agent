# 01 · Core and host contracts

[Overview](../README.md) · [Phases](../ROADMAP.md) · [App boundary](11-integration.md)

## The first vertical slice

The [first coding fixture](../examples/first-turn.md) has two short files. A recorded provider stream asks to read one, proposes a patch, receives an approval, then emits text. The user can inspect each request, refuse a second patch, stop the next turn and reopen the session with its diff and usage intact. Repeat through one real user-configured API when explicitly authorized. This exercises the expensive boundaries before product UI work starts.

The Rust engine takes typed input, emits events and asks its host for capabilities. It never imports Android, starts an app process, assumes POSIX paths or holds global provider credentials. Keep the first workspace small. Start with modules in a few crates, then split compiled dependencies where a minimal host can omit them.

| Proposed component | Responsibilities | Excluded |
| --- | --- | --- |
| `contract` | Versioned IDs, events, permissions, capabilities, errors, bounded payloads, host requests | HTTP, filesystem access, platform UI |
| `engine` | Per-session state machine, prompt assembly, model loop, budgets, turn recovery and cancellation | Concrete sockets, device API, credential store |
| `providers` | Project requests onto each dialect, decode incremental responses, estimate usage | Secret storage, process launching |
| `tools` | Registry, validators, ordinary tools, scheduling, references to results | Unrestricted network or shell handles |
| `host-native` and `cli` | Desktop filesystem, SQLite, networking, CLI consent and terminal behavior | Android dependencies |
| `host-android` | Versioned JNI or thin C boundary, batched events, platform service handles | Desktop HTTP/TLS stack and desktop console dependencies |
| Optional modules | MCP, Rhai, media, pack formats, ACP, tracing exporters, cloud identity adapters | Initialization unless selected |
| Coordination contracts | Start, observe, message, cancel, transfer and inspect delegated runs | Dependency on a running parent LLM or a specific provider |

Follow the [P00 toolchain and ownership decisions](../DECISIONS.md#implementation-boundaries). Consider Serde for typed boundaries, a minimal Tokio configuration for network and timers, bounded channels and a cancellable blocking pool. Do not create one runtime per agent. Compare embedded transport supplied by Kotlin against a single portable transport before shipping overlapping TLS stacks. Compile out unused capabilities. Runtime switches cannot recover binary size. Commit a lockfile when an application exists. Review feature expansion, licenses and target support before adding native dependencies.

## Contract families

| Port | Required semantics |
| --- | --- |
| `Transport` | Send a finalized plan with a destination-bound credential handle. Stream bounded chunks, status, selected headers and terminal error. Cancellation propagates to the socket. |
| `Workspace` | Root capability and display name, normalized relative operations, stable file intent, atomic replacement or explicit weaker guarantee, revision-aware edits and checkpoints. Handle content URIs and unavailable mounts. |
| `ArtifactStore` | Open bounded reads, transactional spool and publish, reference retention, deletion, quota. No untrusted path becomes a handle. |
| `SecretStore` | Create, reference, rotate, revoke, inject a value into allowed fields at final dispatch. The model receives no dereference operation. |
| `SessionStore` | Snapshot, commit a batch of events and indexes, compare owner generations, list history pages, read pending work, reclaim abandoned ownership. One writer per store. |
| `Consent` | Deliver exact effect preview and receive a response tied to the operation and current permission generation. Cancel or expire a pending decision. |
| `HostTools` | Explicitly advertised shell, PTY, device, search, URL and native MCP handlers. Each carries limits and an authorization context. |
| `AgentDirectory` | Resolve an exact target, check eligibility, start with a stable request ID, subscribe, cancel, query status and report limits. |
| `Clock / IDs / telemetry` | Monotonic deadlines, wall time for user records, injectable ID generation and content-free counters for deterministic replays. |

Resolve the host once for each action. A file shown by a phone may belong to a remote workspace. Record the viewing client, authority, account and workspace separately. No local fallback on remote failure. A profile name, path string or model display name is never a stable identity.

## Commands, events and ownership

Submit commands with `clientRequestId` and expected owner generation. Deduplicate by origin and ID, reject conflicting payload reuse. A successful response means durably accepted, separate from provider receipt and completion. A duplicate returns the existing receipt. Commands include create, attach, send, queue, steer, stop, approve, reject, retry, reconcile, fork, side question, branch switch, read range and artifact access.

Give every durable event `schemaVersion, threadId, sessionId, runId, turnId, seq, ownerGeneration, kind, time, payload`. Include `parentRunId, callId, requestAttemptId, causeId` where applicable. Each run belongs to one authority. Order by a sequence allocated on that authority. Use parent references across authorities. No inference from timestamps. Clients resume from a cursor. Resnapshot after a retention gap or ownership change. Display-only deltas may be dropped in favor of the next matching complete snapshot.

| Stage | Emits | Durable before advancing |
| --- | --- | --- |
| Accept | `TurnAccepted`, `ConfigPinned` | Original request, attachment grants, destination, budget reservation, selected versions and delivery ID |
| Assemble | `ContextSelected`, `RequestPrepared` | Manifest, disclosure choices, estimates, redacted capture policy |
| Send | `AttemptStarted`, `ResponseStarted` | Attempt identity and uncertainty boundary before network dispatch, provider receipt if available |
| [Recovery](15-api-recovery.md) | `ResponseSlow`, `AttemptTimedOut`, `RetryScheduled`, `RetryStopped` | Durable requests retain delivery evidence, pinned limits, allowance used, next eligible time and owner. Keep display countdown ticks transient. |
| Stream | `TextDelta`, `UsageObserved`, `ToolDraft`, `ArtifactProgress` | Coalesced text snapshot, completed provider items and necessary continuation data. Drafts never run. |
| Decide | `CallProposed`, `CallRewritten`, `ApprovalPending`, `DecisionRecorded` | Final effective operation, consent scope, timeout and decision |
| Execute | `EffectStarted`, `EffectFinished`, `EffectUnknown` | Intent before side effect, result and references after. A denied call also has a result. |
| Continue | `ToolResultReady`, `AttemptStarted` | A complete ordered provider-compatible call/result group. No second user submission. |
| Finish | `Completed`, `Cancelled`, `Failed`, `Interrupted` or `NeedsReview` | One terminal outcome per run and release of unused reservations. Resolve uncertain effects with new linked records. |

A turn may have many provider attempts and several batches of tools. Keep an explicit state for parked approval, rate-limit wait, partial results and cancellation requested. An approval wait frees the network slot. Cancellation cuts off new scheduling, cancels descendants and host requests, drains bounded acknowledgments and records surviving work. Never show confirmed cancellation based on a disconnected UI. A terminal run cannot receive a second completion. Reconciliation may release a queue gate later without altering history.

### Concurrency and backpressure

Apply the [shared process memory budget](16-memory-budget.md) to every session mailbox, backing buffer, page cache, tool, request and in-process child. Both bytes and item count must fit. Keep independent capacity for control events. Use the [P04 checklist](16-memory-budget.md#p04-checklist) before accepting the durable store.

- One mailbox serializes state changes per active session. A single active main writer accepts ordinary sends in order. Side questions and children take immutable snapshots and independent cancellation handles. Steering follows adapter support, otherwise offer queue or interrupt.
- Use independent bounded queues for control and bulk data. Reserve capacity for cancellation, approval and terminal events. Backpressure provider reads, coalesce display text, spool large results and cap pending bytes. Slow clients can fetch a snapshot. Disconnect a consumer that cannot catch up without discarding authoritative results.
- Reads may overlap under resource limits. Serialize writes with overlapping workspace paths. Treat shell, device and opaque MCP effects as conflicting until explicitly classified. Order call results by original call order when building the next request. Stream user progress as it happens.
- Check cost and tool budgets before each scheduling step, including background compaction. Detect repeated identical failures with unchanged inputs. Stop and explain the loop after a small configurable bound. Never use wall-clock changes to extend a deadline.

## Persistence and recovery

Under [D04](../DECISIONS.md#accepted-p00-decisions), Rust owns each execution host’s private SQLite database for AntiGem Agent, including file creation, schema versioning, migrations, writes, reads, checkpoints and recovery. P01 exercises the same store contract in memory. Kotlin provides an allowed private storage root, presents events and requests pages through Rust. Go transports approved service operations. Neither opens the Rust database. Keep the existing app queue and other agents' storage independent.

Evaluate WAL with short write transactions and bounded checkpointing. [SQLite WAL](https://www.sqlite.org/wal.html) has same-host constraints. Transfer authorized records and artifact references across devices. Never give a remote viewer a live database file or direct SQL access.

| Proposed records | Critical keys and rules |
| --- | --- |
| Threads, bindings, sessions | Stable public thread, native binding and last confirmed cursor per continuation identity. Unique active owner generation. |
| Runs, turns, commands, attempts | Unique client receipt, parent, sealed configuration revision, provider attempt ID, state, deadlines and terminal reason. |
| Messages, parts, events | Ordered ranges with stable cursors, text snapshots, provider-preserved typed parts, tool pairs and artifact handles. Avoid one write per token. |
| Calls, effects, decisions | Scope, tool revision, redacted argument digest, idempotency support, checkpoint, result and unresolved state. |
| Budget reservations, usage | Per request, route, branch and task tree. Record estimated, reported and unknown separately. |
| Context manifests, summaries, handoffs | Source revisions, omitted ranges, retrieval permissions and receipt. Never index protected continuation data. |
| Memories, package records, catalogs | Separate scope and retention. Keep deletion markers, schema generation, approved grants and last good revision. |
| Artifacts | Owning namespace, content identity, size, MIME, reference count and retention class. Keep attachments separate from disposable previews. |

Write attached files into a private staging area, publish a durable object before committing its reference, then collect orphaned objects after a grace period. Account for failed renames, quota exhaustion, unmounted providers and interrupted migrations. Keep a format version, recoverable snapshot and transaction per migration. Refuse writes from a downlevel reader. Page by key, load tool bodies on demand and index only permitted text. Make content search optional.

| Last confirmed point | Restart action |
| --- | --- |
| Accepted but no dispatch intent | Recover queued work under original binding. Reconfirm if policy, destination or owner changed. |
| Dispatch intent, missing acknowledgment | Query supported provider status by receipt. Otherwise show uncertain delivery and possible charge. Do not resend automatically. |
| Partial text or unfinished arguments | Restore saved text marked partial. Discard executable drafts. Offer supported resume or an explicit new turn. |
| Approval outstanding | Reissue only if the same intent and grants still match. Expire old response handles. |
| Effect started, no result | Compare file revisions, host operation status or external receipts. Record observed success, failure or unknown. Never blindly repeat. |
| Result committed, next request unsent | Resume from the committed pair if native protocol and current permissions allow it. |
| Native continuation invalid or redacted away | Retain a readable transcript and offer a reviewed portable handoff. |
| Disk full before an irreversible call | Refuse new effects until the journal is writable. Preserve in-progress failure details in a bounded fallback if possible. |

**Acceptance**. Inject process death on both sides of every durable boundary. Attach two clients while ownership changes. A stale owner cannot authorize a write. No duplicate chargeable attempt is scheduled after ambiguous delivery. Uncertain external outcomes stay visible. Test a 100,000-message history with bounded first paint, paging and trimming. See [evidence plan](12-acceptance.md).
