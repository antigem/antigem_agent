# Linux x86_64 · Evidence by requirement

[Release review](../release.md) · [Incomplete run and next steps](../../progress.md#p20-transfer) · [Requirements](../12-acceptance.md) · [Test design](../14-offline-testing.md)

**Provisional mapping.** P20 was paused before the final machine-readable record. The generated record's `coverage` map lists every fixture for each requirement. Its `cases` entries contain fixture revision, elapsed microseconds and recorded assertion count in that order. Counts exclude additional Rust assertions. Replay an individual case with `cargo sim case ID --seed 37`. A passed case applies only to its tested contract. Historical run links supply the setup and reasoning behind the checks.

## Acceptance

| ID | Principal evidence | Scope and limit |
| --- | --- | --- |
| A01 | `duplicate-send`, `embedded-rotation`, `host-stream`, `release-rollback` | Durable receipt, original queue order, late events, resume and duplicate rendering. A provider's receipt is separate. |
| A02 | `chat-splits`, `dialect-matrix`, `call-continuation`, `route-http` | Independent framing, UTF-8 splits, incomplete calls, usage, transport loss. No hosted acceptance claim. |
| A03 | `preview`, `provider-editor`, `http-peer` | Blank and edited profiles, required input, schema conflicts, exact approved body. Hidden upstream processing is unknown. |
| A04 | `provider-editor`, `route-http`, `release-coverage`, [credential test](../../sim/credential.py) | Scoped fake vaults, custom destinations, redirect and credential refusals. No live refresh or subscription accounts. |
| A05 | `hook-policy`, `workflow-recovery`, `delegation-paths`, `agent-mcp-parity`, `host-decision` | Direct and nested denial, separate client and actor authority, reviewed program and role boundaries. Unmediated executables require trust. |
| A06 | `file-boundaries`, `file-conflict`, `file-swap`, `edit-journal`, `acp-files` | Disposable roots, changed revisions, expired decisions, symbolic links, rechecks and recovery. An external editor's text replacement lacks a cross-process atomic comparison. |
| A07 | `trace-retention`, `image-ingest`, `package-archive`, `release-transcript` | Split canaries, hooks, media metadata, tool and private history exclusion. Heuristics cannot identify every unknown secret. |
| A08 | `mcp-live-change`, `mcp-search-prefix`, `mcp-oauth`, `mcp-stdio` | Revoked handles, stale discovery, account change, refresh, reconnection and prefix equality. Provider cache acceptance is unknown. |
| A09 | `memory-lifecycle`, `context-selection`, `embedded-pressure` | Scoped approval, correction, tombstones, compaction, opt-out and local recovery. No real app memory synchronization. |
| A10 | `btw-isolation`, `volatile-pressure`, `embedded-side`, `acp-extensions` | Volatile local branch, separate cancellation and denial of tools. A remote provider or client can retain its copy. |
| A11 | `child-budget-race`, `child-branch`, `native-interrupt`, `picker-child` | Pinned destinations, bounded reservations, ancestry, conflicting writers, native and ACP controls. Native services are scripted. |
| A12 | `handoff-round-trip`, `handoff-modes`, `handoff-acp`, `host-ownership` | Quota, missing ranges, review, lost receipt and revalidated return. No automatic account change or upstream summary. |
| A13 | `package-layouts`, `marketplace-review`, `package-archive`, `package-rollback` | Untrusted layouts, collisions, traversal checks and approval invalidation. No vendor installation or live marketplace. |
| A14 | `image-routes`, `image-job`, `image-disconnect`, `child-image`, `acp-images` | Synthetic image bytes, mask, handle, quote and charge receipts. No model output quality or actual billing evidence. |
| A15 | [Agent ledger](../acp-agent-v1.md), [client ledger](../acp-client-v1.md), `picker-cancel`, `acp-lost` | v1 agent, client and optional services, dropped updates and cancellation. Independent SDK coverage is narrower than the scripted cases. |
| A16 | `agent-mcp-scope`, `agent-mcp-lost`, `host-loss`, `host-migrate` | Two MCP callers, repeated child ID, one desktop fixture patch and no phone fallback. No installed linked service. |
| A17 | `crash-after-write`, `embedded-exit`, `host-crash`, `release-rollback` | Journal failures, controlled process exits, failed migrations, post-upload holds and one-time recovery. Other kernel and filesystem failures remain possible. |
| A18 | `embedded-grants`, `embedded-rotation`, `host-matrix`, `host-migrate`, [store test](../../store/tests/hosts.rs) | Synthetic identity, ABI admission, revoked resources, separate histories and offline fallback restrictions. Cross-builds cannot establish physical restore behavior. |
| A19 | `catalog`, `release-coverage`, [catalog CLI](../../sim/catalog.py) | Pinned source union, refusal on unsafe changes, manual activation and rollback. The provider inventory is a snapshot. |
| A20 | `workflow-corpus`, `workflow-limits`, `workflow-recovery`, `workflow-pressure` | Structured and restricted Rhai execution, data and worker limits, interruption and blocked replays. No claim about model-generated script reliability. |
| A21 | `trace-retention`, `handoff-privacy`, `host-stream`, `release-transcript` | Retention, purge, disclosure revocation, filtering and restricted recovery text. User exports, other parties and backups have separate retention. |
| A22 | `api-recovery`, `api-recovery-restart`, `retry-copy`, `embedded-retry`, `route-http` | Scripted deadlines, retry precedence, cancellation and explicit uncertain delivery. No vendor guarantees inferred. |
| A23 | `capacity-race`, `pressure-control`, `huge-entry`, `children-share`, `host-stream`, `long-chat` | Actual allocation admission, pressure, large artifacts, stalled readers and retained growth. External processes and managed host memory are separate. |

## Workloads

The remaining measurements are listed in the transfer handoff. Earlier detailed comparisons remain tied to their named revisions.

| ID | Measurement | Remaining uncertainty |
| --- | --- | --- |
| B01 | [Eleven interleaved launches and 30-minute idle](../../sim/release_costs.py) per primary build, [five per feature configuration](../../sim/feature_costs.py), [baseline](../../sim/baseline.py) and B11 store opens | Filesystem caches can be warm. UI and network idle behavior require separate measurements. No tail-percentile claim. |
| B02 | `event-burst`, `slow-viewer`, `embedded-interrupt`, `host-stream` | Actual host batching and cancellation with synthetic input. UI frame pacing requires a device. |
| B03 | `history-window`, `context-selection`, `handoff-long` and [separate CLI scaling](../../sim/thread_scale.py) | Indexed 100K windows and sparse selection. Transfer time includes scanning exclusions. |
| B04 | `catalog`, `tool-projection`, `mcp-scale`, `package-index` and [MCP sampler](../../sim/mcp_bench.py) | 338 catalog IDs, 1,000 synthetic tools and 1,000 package entries. No online directory lookup. |
| B05 | `mcp-live-change` and `mcp-search-prefix` | 240,000 bytes of stable synthetic history and controlled list transitions. Equality of input bytes does not establish a cache hit. |
| B06 | `workflow-corpus` and [matched workflow sampler](../../sim/workflow_bench.py) | Native, Code and Hybrid with the same scripted route. Synthetic charges are scenario-specific and cannot be summed as real currency. |
| B07 | `media-pressure`, `image-routes`, `image-disconnect` and [image guide](../media.md) | Normalized input, bounded previews and held job receipts. No real background service or provider job. |
| B08 | `child-collision`, `child-cooldown`, `child-pressure`, `native-contention` and `handoff-policy` | Overlap, rate limits, private side requests, queue pressure and arbitration. No vendor quota measurement. |
| B09 | `job-lifetime`, `embedded-retry`, `embedded-interrupt`, `embedded-pressure`, `handoff-round-trip` and B01 idle samples | Supervised processes, rotation, approval and binding changes. No power or thermal measurements. |
| B10 | `storage-failure`, `crash-after-write`, `host-crash`, `release-rollback` and [cross-version test](../../sim/rollback.py) | Private SQLite, fault injection, derived-index repair, old writer refusal and separate restoration. User backup quality is unknown. |
| B11 | `long-chat` and [independent summary](../../sim/summary.py) | Five waves and fifteen fresh measured processes at fixed work. Report tracked allocations, RSS, settled growth and release of leases separately. |
