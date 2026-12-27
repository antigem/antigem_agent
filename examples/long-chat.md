# Long-chat memory test plan

[Memory budget](../docs/16-memory-budget.md) · [P04](../ROADMAP.md#p04) · [Acceptance](../docs/12-acceptance.md) · [Offline runner](../docs/14-offline-testing.md)

**A23** covers correctness and resource limits. **B11** measures the actual footprint of a long conversation. These are future cases. The P01 launch samples and P02 transport checks do not establish long-chat memory usage.

## Reproducible input

Use a private temporary project, an isolated synthetic provider and release-mode standalone engine. Run the fixture generator separately, then exit it before measuring. Stream fixtures to disk in bounded batches. The observer must count events and retain a small rolling sample instead of holding every event. Keep the measurement process separate from the engine. Never use the user's actual history.

1. Prepare **1,000**, **100,000** and **1,000,000** logical messages with the same schema, stable seed and bounded text per message. Give each history the same final 100 messages, working set, tool groups, prompt and eligible context. Older rows contain unique searchable markers, including markers at page boundaries. Report event count and disk size separately from message count.
2. Prepare one chat with a 100 MiB logical message and a 500 MiB synthetic job result. Stream chunks into authorized test artifacts. The wire carries metadata and bounded ranges. Test an oversized raw envelope separately and expect rejection. These sizes are deliberately above normal preview and spool limits. Exercise both legitimate range access to existing artifacts and quota failure while producing new ones.
3. Add a very long single line, multibyte boundaries, thousands of tiny empty parts, a private canary, two overlapping edits and an unresolved receipt. Add images, background jobs and child sessions as their phases land.
4. Use real data for the million-message comparison. An optional 10 GiB history exercise may use a separate storage-rich host. Preflight available disk space, RAM and run time. Report any downscaled or omitted fixture as a coverage gap. Never fill a personal disk or a real app data directory.

## A23 · Correctness under pressure

| Case | Exercise | Required outcome |
| --- | --- | --- |
| `history-window` | Reopen at the newest page, navigate back and forward, switch between ten chats and return to the end. | Both item and byte limits hold. Stable cursors continue across evictions. No missing, duplicated or reordered entries. |
| `huge-entry` | Open the large artifact, view first, middle and last ranges, then jump to the next message. | Bounded preview, correct ranges, cursor advances, no full-size read or accidental model upload. |
| `pressure-control` | Reserve most ordinary capacity. Request another large result while an approval is waiting, then cancel. | Backpressure, eviction, spooling or a visible refusal. Cancellation and terminal receipt still succeed. No ordinary work uses the reserve. |
| `budget-reload` | Lower the budget during a live stream, then restore defaults. Try a negative, overflowing and impossible combination. | Block new growth while draining. Preserve active data. Invalid configurations keep the last valid policy. |
| `capacity-race` | Race two consumers for the last reservation. Clone a shared reference, fail a resize and drop owners in different orders. | No oversubscription or double charge. The last owner releases the backing charge exactly once. |
| `slow-viewer` | Delay acknowledgments during a long stream. Detach and reattach a viewer. | Pending bytes and items stay bounded. Read the durable tail by cursor. One final outcome. |
| `spool-full` | Inject quota exhaustion, storage refusal or process death during a large write and reopen. | No unbounded fallback allocation. Preserve committed history and pending receipts. Reclaim orphaned temporary files safely. |
| `retry-copy` | Inspect an allowed request, retry it safely with a synthetic peer and then cancel during upload. | Identical approved payload, bounded live copies, no leaked reservation or repeated tool action. |
| `volatile-pressure` | Exhaust memory while /btw is open. Deny disk-backed fallback for the side payload. | No side content in temporary files, durable records, logs or a later main request. A bounded refusal is acceptable. |
| `children-share` | Start the parent and two children, queue more work and request an image preview. | One shared pool. Work blocks or degrades safely. The original parent can stop the tree. Report external process memory separately. |

For each applicable case record tracked current and high-water bytes, reserved control space, queue depths, open files, blocked work, cache evictions, spilled bytes and final durable records. Assert actual output, not just a successful return code. A refusal only passes in a case that explicitly expects it. Normal Balanced text work must still complete.

## B11 · Memory versus history length

For each history length, run a fresh standalone process using the same binary, settings and clock-independent script. Perform at least five interleaved runs per size under the [comparison protocol](../docs/12-acceptance.md#performance-experiment-design). Keep the benchmark executable separate from any launcher whose own startup peak could distort results.

| Stage | Actions and observation |
| --- | --- |
| Cold open | Open the existing store and load the tail. Record ready time, fetched rows, bytes, handles, resident memory and peak. No scan or preload proportional to total history. |
| Active chat | Send one identical synthetic turn. Scroll back through 20 pages, seek an old marker, expand a tool preview, return to the newest window and close the detail view. |
| Sustained use | Perform 100 switch, reopen and page cycles in one process. Sample after every ten cycles. Include a cancel and a retry. Confirm a bounded number of resident windows and released request buffers. |
| Settled | Return to one identical visible window. Wait for the configured eviction timeout plus five seconds under a real clock. Sample for ten seconds and record the median. Keep no extra sample arrays inside the measured process. |
| Close | Close the active chat and drain background work. Check outstanding reservations, live statements, jobs, sockets, file descriptors and remaining cache bytes. Record allocator retention separately. |

### Proposed Balanced release criteria

- Tracked allocations plus reservations stay at or below **64 MiB**. Ordinary work may use at most **60 MiB**. A counter violation fails even if process memory is low.
- For each ordinary text run, measured standalone peak resident memory stays **below 128 MiB** and settled memory stays **at or below 64 MiB**. Include request assembly, retry and cleanup spikes. Use an OS high-water measure where available and a sampling series for attribution. Report unsupported metrics as pending.
- Across matched runs the median settled footprint for either larger history may exceed the 1,000-message median by **at most 8 MiB**. The same limit applies to growth between the warmed tenth cycle and the hundredth. Investigate sustained upward trends even below that threshold. Require no history-length-sized allocation, no growth in unreleased handles and no outstanding completed-run leases.
- Preserve all content and compare the emitted provider request and effect count with the small-history case. For the text fixture, no dropped user input, reduced context, disabled policy or refused normal turn can be counted as a memory improvement.
- Repeat the oversized artifact, media and simultaneous-child cases separately. Apply the same 128 MiB peak threshold to the range-read text case. For media and children, compare identical active work against short history and enforce the same 8 MiB growth threshold. Report full peak, active children and external runtimes instead of hiding those costs behind the text result.
- For a future embedded build, measure baseline and candidate app PSS, native heap and managed heap separately on the same physical device. Report the incremental chat cost and total process cost. Do not claim an absolute app ceiling from desktop results.

### Evidence to retain

| Target and revision | Preset | Messages | Stored bytes | Peak process MiB | Settled MiB | Growth vs 1K | Tracked peak | Outcome |
| --- | --- | ---: | --- | --- | --- | --- | --- | --- |
| Pending | Balanced | 1,000 | — | — | — | Reference | — | Planned |
| Pending | Balanced | 100,000 | — | — | — | — | — | Planned |
| Pending | Balanced | 1,000,000 | — | — | — | — | — | Planned |

Attach the seed, build options, platform metric, sampling interval, per-run results, observed disk traffic, stage of peak, failures and any unmeasured scope to the [evidence log](../evidence.md). Do not replace pending rows with estimates or simulator-reported memory counters alone.
