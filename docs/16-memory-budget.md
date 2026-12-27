# 16 · Keeping long chats within a memory budget

[Roadmap](../ROADMAP.md#p04) · [Storage](01-core.md#persistence-and-recovery) · [Context selection](07-memory.md) · [Performance evidence](12-acceptance.md) · [Stress cases](../examples/long-chat.md)

**Design for P04 and later phases.** The owner wants comfortable scrolling and normal tool use without a growing transcript pushing chat memory into the 200–500 MB range. The values below are engineering targets. The [evidence log](../evidence.md) records the hosts and workloads measured so far.

## What a user should experience

Open yesterday's million-message conversation directly at its newest messages. Scroll back without loading everything in between. Open a large tool result at the relevant line. Run another turn while paging. Return to the end and reclaim the older pages. Reopening, searching, switching chats and exporting should not need a second complete transcript in RAM.

Use **Balanced** by default. A user can lower memory use on a constrained phone or allow extra caching on a desktop. Keep the following independent:

1. **History on disk** preserves messages and artifacts under the user's retention policy. Evicting a page from RAM must never delete a saved message.
2. **Content in RAM** includes the visible window, active turn, in-flight requests, caches, queued data, tools and children. One shared budget covers all concurrent work in an engine process.
3. **Context sent to a model** follows the profile's token, privacy and cost limits. Changing how much history is on screen must never silently change the prompt. Large context can be assembled from disk in chunks.
4. **Actual process memory** also includes allocator retention, stacks, TLS, SQLite, mapped pages and native libraries. Measure this separately. An application-level buffer counter cannot guarantee a fixed resident memory ceiling.

## Presets and measurable goals

All sizes are binary units. Limits are ceilings, never amounts to allocate at startup. Use one pool per Rust engine process, shared by every profile, chat, side question and child. Independent OS processes get separate measurements. A second CLI process cannot be assumed to share this pool.

| Setting | Compact | Balanced | Roomy |
| --- | ---: | ---: | ---: |
| Tracked allocations and reservations across the process | 48 MiB | **64 MiB** | 96 MiB |
| Within that total, reserved for control and recovery | 3 MiB | 4 MiB | 6 MiB |
| Maximum attributable to one foreground chat | 28 MiB | 40 MiB | 60 MiB |
| All inactive chat caches combined | 2 MiB | 6 MiB | 12 MiB |
| Visible and prefetched text per active chat | 4 MiB | **8 MiB** | 12 MiB |
| Desired visible messages, subject to bytes | 30 | 50 | 100 |
| Adjacent pages to prefetch | 0 | 1 | 2 |
| SQLite page-cache target across connections | 4 MiB | 8 MiB | 12 MiB |
| Simultaneous active children | 1 | 2 | 3 |
| Decoded media within the active chat limit | 6 MiB | 12 MiB | 20 MiB |

The per-chat and category limits overlap. They do not add capacity. The Balanced pool permits at most 60 MiB for ordinary work and holds 4 MiB for cancellation, approval, terminal events and durable receipts. For example, 32 MiB of foreground work, 10 MiB for each of two children and 8 MiB of shared caches exhaust ordinary capacity. A new 6 MiB preview must wait, shrink or displace reconstructible content. It cannot borrow from the control reserve.

For the **Balanced text-chat workload**, target no more than 64 MiB of settled process memory and a **peak below 128 MiB** through the [long-history comparison](../examples/long-chat.md). Use fresh-process absolute peak RSS or the equivalent resident measure for the CLI. For future embedded clients measure the paired incremental cost of the chat feature and also report the full app footprint. These goals leave room for normal bursts. Do not present them as implemented limits. Treat a repeatable breach as a regression to address before accepting the workload. Retain the smaller ordinary-chat and idle goals in [the performance plan](12-acceptance.md#resource-budgets).

## User controls

Offer **Memory and storage** with a preset, total RAM budget, history window, automatic pressure handling and **Advanced**. Provide a CLI profile representation first and expose the same versioned schema through the future app. A user can override each policy setting individually, inspect its effective value, reset one group, reset all or clone a preset. Show a live breakdown by category and chat, peak, evictions, disk usage and why any limit is lower than requested. Do not log private content.

The host owner chooses the process budget and safety limits. Profiles, chats and roles can request smaller shares within that envelope. A project, plugin, model or imported profile cannot raise the host budget. Settings remain local to the execution host. A remote adjustment requires access to the selected host. A disconnect must not change the viewing device's policy.

| Advanced group | Independently configurable settings | Balanced starting point |
| --- | --- | --- |
| Process | Total, protected reserve, per-chat share, aggregate inactive share, pressure trigger, trim target, recovery delay, inactive timeout | 64, 4, 40 and 6 MiB. Start trimming at 75% of total, aim for 60%, wait 5 s before prefetch returns. Drop inactive pages after 60 s. |
| History | Visible count and bytes, page records and bytes, preview bytes per item, prefetch distance, warm inactive chats, pin-to-end behavior | 50 messages or 8 MiB, whichever comes first. Fetch up to 50 events or 256 KiB including envelope per v1 page. 32 KiB preview per item, 1 adjacent page, 2 warm chats. |
| Database | Total page-cache target, open readers, statement cache entries, blob chunk size, query batch size, checkpoint threshold, idle connection timeout, mapped bytes | 8 MiB shared, 2 readers and 1 writer, 32 statements per connection, 64 KiB chunks, 50 rows, 8 MiB WAL checkpoint trigger, 30 s reader timeout, mapping off initially. |
| Provider | Resident request scratch, spool threshold, transfer chunk, response bytes, event bytes, draft arguments per call and aggregate, concurrent attempts | 4 MiB scratch, 1 MiB spool threshold, 64 KiB chunks, 4 MiB text response by default, 1 MiB event, 128 KiB per draft and 1 MiB aggregate, 2 concurrent attempts. |
| Display and queues | Pending display bytes and items, update cadence, partial-save cadence, command backlog, output detail bytes | 512 KiB or 128 updates, 40 ms text batches, 500 ms partial saves, 32 queued descriptors, 256 KiB detail window. First visible text and critical receipts bypass batching. |
| Tools and scripts | Parallel reads, preview size, resident output per job, aggregate job buffers, workflow data, script cache | 4 reads, 32 KiB preview, 512 KiB per job, 4 MiB aggregate, 4 MiB workflow data, 1 MiB script cache. |
| Context and discovery | History lookups per page, summary input chunk, memory-index entries, schema cache, provider metadata, search results per page | 32 lookups, 256 KiB input chunks, 8 index entries, 4 MiB schema cache, 2 MiB provider metadata, 20 results. Keep model token limits separate. |
| Images | Thumbnail entries and decoded bytes, decoder workspace, simultaneous decodes, largest decoded preview, maximum input dimensions and pixel count | 16 thumbnails or 4 MiB, 2 MiB scratch, 1 decode, 6 MiB preview, 16,384 px per side and 32 megapixels input. All decoded allocations including scratch must fit the 12 MiB media limit. |
| Children and side chats | Active children, child working share, simultaneous side requests, wait queue size, child report preview | 2 children, 12 MiB per child, 1 side request, 32 queued descriptors and 32 KiB report. Parent and children still share the root pool. |
| Private disk use | Temporary spool per job and overall, temporary file lifetime, disposable preview cache, minimum free space, trace bytes and age, durable history warnings | 128 MiB per job, 512 MiB overall, 1 h abandoned spool expiry, 256 MiB preview cache, 256 MiB free-space floor, detailed tracing off. Warn at 2 GiB history and allow adjustment. No automatic deletion of saved chats. |

**Validation.** Keep optional features switchable. Zero prefetch, zero warm chats and zero optional cache mean off. Reject invalid sizes, negative counts, overflow, reserve greater than available memory, inverted thresholds and settings below the minimum safe working set. Display supported ranges, exact units, source of inherited values and any protocol or host constraint. Never turn zero into unlimited. Require an explicit choice to raise a limit beyond Balanced. Show a warning when an advanced combination could approach the user's unwanted memory range.

Protocol maxima, checked arithmetic, privacy protections and space for irreversible-effect receipts are safety boundaries. A user may lower the relevant tunable limit. They cannot enlarge the v1 wire format by editing a memory preference. A 100-message window can span multiple bounded event pages. An event and a rendered message are different units.

Apply decreases by stopping new allocations in the affected pool and evicting safe caches immediately. Allow already admitted work to drain or offer cancellation. If usage is still above the new ceiling, report the change as pending and keep the old reservation accounted for. No sudden deletion, automatic prompt truncation or replay. Increases allow future growth on demand. Keep a last-known-good profile on invalid edits.

### Proposed settings schema

Use JSON and the same validated pointer editing model as the [existing CLI](cli.md). This is the proposed resolved Balanced configuration for the execution host. The [CLI](cli.md#memory-and-storage) supports this configuration. Disabled and future features use no reservations until their consumer is active. Persist only the preset, version and explicit overrides. Provide a complete resolved view for editing and export. Unknown fields, values outside supported ranges and aliases that disagree with an existing provider setting must produce a useful error.

```json
{
  "resources": {
    "version": 1,
    "preset": "balanced",
    "budget_mib": 64,
    "control_reserve_mib": 4,
    "foreground_chat_mib": 40,
    "inactive_total_mib": 6,
    "trim_start_percent": 75,
    "trim_target_percent": 60,
    "recovery_delay_ms": 5000,
    "inactive_timeout_s": 60,
    "history": {
      "visible_messages": 50, "window_mib": 8, "page_events": 50,
      "page_kib": 256, "preview_kib": 32, "prefetch_pages": 1,
      "inactive_chats": 2, "trim_on_return_to_end": true
    },
    "sqlite": {
      "cache_total_mib": 8, "readers": 2, "statements_per_connection": 32,
      "chunk_kib": 64, "query_rows": 50, "checkpoint_mib": 8,
      "reader_idle_s": 30, "mapped_mib": 0
    },
    "provider": {
      "scratch_mib": 4, "spool_after_mib": 1, "chunk_kib": 64,
      "max_response_bytes": 4194304, "event_kib": 1024,
      "draft_kib": 128, "draft_total_kib": 1024, "concurrent_attempts": 2
    },
    "queues": {
      "display_kib": 512, "display_updates": 128, "flush_ms": 40,
      "save_ms": 500, "commands": 32, "detail_kib": 256
    },
    "tools": {
      "parallel_reads": 4, "preview_kib": 32, "job_buffer_kib": 512,
      "job_buffers_mib": 4, "workflow_mib": 4, "script_cache_mib": 1
    },
    "context": {
      "lookup_rows": 32, "summary_chunk_kib": 256, "index_entries": 8,
      "schema_cache_mib": 4, "catalog_mib": 2, "search_results": 20
    },
    "images": {
      "thumbnail_count": 16, "thumbnail_total_mib": 4, "scratch_mib": 2,
      "concurrent_decodes": 1, "preview_mib": 6, "max_side_px": 16384,
      "max_input_pixels": 32000000, "decoded_total_mib": 12
    },
    "children": {
      "max_active": 2, "per_child_mib": 12, "side_requests": 1,
      "wait_queue": 32, "report_kib": 32
    },
    "disk": {
      "job_spool_mib": 128, "total_spool_mib": 512, "orphan_ttl_s": 3600,
      "preview_cache_mib": 256, "min_free_mib": 256,
      "trace_mib": 0, "trace_ttl_s": 86400, "history_warning_mib": 2048
    }
  }
}
```

For example, set `/resources/history/visible_messages` to 80 while keeping `window_mib` at 8. Eighty short messages may fit, while one enormous result gets a preview and a handle. The extra visible-message allowance cannot increase the byte ceiling.

Reconcile settings that also exist on a provider or role through one effective limit. For example, a provider requesting 16 MiB response capacity under a 4 MiB host policy receives at most 4 MiB. Show both values and explain the effective one. Raising the host setting must not raise the provider's own limit automatically. When upgrading older profiles preserve their stricter constraints. Retain disabled features without reserving any of their allocations.

## P04 checklist

These are substeps of [P04.1](../ROADMAP.md#p04), counted together as one roadmap step. Later features must satisfy the same rules as they land. Leave these unchecked until implemented and reviewed.

- [x] **M1** Resolve presets and overrides into a validated host policy. Expose the effective limits, pressure state, current and high-water bytes, pending changes and a reset action in the CLI.
- [x] **M2** Route growing allocations through shared byte reservations. Protect cancellation, final events and receipts. Test concurrent reservations, failed growth, early return, retained references and cancellation.
- [x] **M3** Store bounded rows and private artifacts. Page in both directions by cursor and bytes. Drop cold pages, statement state, inactive sessions and oversized scratch buffers.
- [x] **M4** Bound request preparation, preview, streaming, retries, tool result collection, export and recovery. Use artifact handles or a safe refusal instead of a whole-file allocation.
- [x] **M5** Exercise pressure, revocation, slow viewers, insufficient disk, restart and live policy changes. Show no duplicate effects, hidden data loss or secret disclosure.
- [x] **M6** Register [long-chat cases](../examples/long-chat.md) in the offline suite. Record release-mode process memory and budget counters separately for each tested host. Mark unmeasured targets explicitly.

## Implementation notes

### Where the current Rust code needs attention

The P01–P02 starting point is recorded here so future phases can identify the intended change even if paths move.

| Starting point | Long-chat requirement |
| --- | --- |
| [Contract framing](../contract/src/lib.rs) limits each encoded v1 message to 256 KiB and pages to 50 events. | Retain both bounds. Check estimated size before encoding and stop a bounded writer on overflow. Page large detail separately from the summary. |
| [Volatile session store](../engine/src/store.rs) keeps events and command receipts in collections and debits their encoded length. | Keep it for replay. Persist long-running sessions incrementally. Encoded size misses allocation capacity, index entries and temporary copies. Do not restore the entire event list or receipt map on open. |
| [Active run](../engine/src/lib.rs) accumulates call/result pairs and uses shared request references. | Count copy-on-write growth when old readers still hold the request. Bound cumulative pair bytes and IDs. After a turn, keep only the required summary and durable references. |
| [Request preparation](../providers/src/plan.rs) constructs JSON and an owned body before the size check. [HTTP](../native/src/http.rs) passes plans to asynchronous work. | Avoid simultaneous full message trees, serialized bodies and cloned previews. Share immutable approved bytes or a private bounded spool. Check sizes during construction and dispose of retry state promptly. |
| [Chat decoder](../providers/src/chat.rs) already has frame, response and argument limits. | Also bound aggregate draft bytes, the number of partial calls, expanded JSON, redaction buffers, output batches and bytes held by slow consumers. Never execute an incomplete call. |

### Reservation and eviction

1. Pass a shared budget handle to stores, provider clients, tools, agents and viewers. Before growth, reserve against the process total and every applicable category and chat limit in one atomic decision. Include temporary old and new buffers during reallocation. Check multiplication and addition before converting lengths to platform-sized integers.
2. Charge allocated capacity, metadata and queue entries, including empty items. Retained slices can keep much larger backing buffers alive. Attach the charge to the backing allocation until the last reference drops. Count shared backing once at the process level. Charge independent copies separately. Bound item counts as well as bytes.
3. Use fallible allocations and bounded writers for untrusted sizes. [Rust vector reservation](https://doc.rust-lang.org/std/vec/struct.Vec.html#method.try_reserve_exact) can request capacity before writing. Retain an allowance for allocator rounding. Drop unusually large reusable buffers after the operation. Avoid a contended global lock on every byte or token by leasing bounded chunks from the shared pool.
4. At the pressure trigger, suspend prefetch, evict inactive pages, discard reconstructible thumbnails, release stale indexes and close excess idle readers. Work back toward the trim target. Preserve unsaved drafts, pending effect receipts and active approval state. Return from pressure gradually. Respond to an explicit host pressure signal even below the configured trigger.
5. If capacity still cannot be reserved, stream smaller chunks, park background work, downsample or spool if authorized. Bound parked work and never wait for memory held by the same blocked operation. If progress is impossible, return a clear budget error and name the limiting setting. Leave cancellation available. Do not retry a paid request because a local allocation failed.
6. Instrument actual process memory as an independent safety signal. For long-running processes with a supported source, trigger the same trim path when memory rises outside the accounted pool. Use host callbacks or rate-limited samples during activity. Do not spin an idle service for monitoring. If the operating system or allocator retains memory, report the gap even when accounting returns to zero.

### Storage and paging

- Use a composite index by owner, thread and sequence. Seek from the visible cursor in the requested direction with a row limit. Fetch bounded metadata first and load approved bodies only up to the remaining byte allowance. Avoid a growing offset, full-history sorting, aggregate transcript strings or per-message resident indexes. Restore a bounded checkpoint and recent event tail. Keep receipt lookup indexed on disk.
- Do not put a 100 MiB body in one hot row. [SQLite can encode a complete row during processing](https://www.sqlite.org/limits.html). Store large content in bounded chunks or a separate private file with a stable ID, length, offsets and preview. Read ranges on demand. A single oversized item must advance the cursor with a placeholder and remain accessible. Never loop on an item that cannot fit.
- Set a [page-cache target](https://sqlite.org/pragma.html#pragma_cache_size) for each open database connection, sharing the allowance across connections. SQLite's suggestion is not an allocator ceiling. Account separately for sorts, temporary tables, statements, backing pages and open cursors. Avoid unbounded memory mapping and in-memory temporary tables. Bound reader lifetimes so an abandoned reader cannot hold a checkpoint indefinitely.
- Separate authoritative messages and media from disposable caches and temporary files. Use atomic publication and recoverable references. Clean up abandoned scratch files after restart without abandoning a pending effect. If disk is full, shed disposable data and stop new effects that cannot be journaled. Do not collect the remaining output into RAM. Preserve existing history and show storage options.

### Provider, UI and tool boundaries

- Select context incrementally using metadata, source permissions and token estimates. Read the selected content once into a bounded serializer. Keep preview and dispatch tied to identical approved bytes, including across retries. A spool stores sanitized application content only, never credentials. Inject auth at send time. Data forbidden from disk, including volatile side questions, must fit a bounded in-memory path or be declined.
- Preserve the newest input, required instructions, tool-call groups and provider continuation rules. If they cannot fit, offer an explicit smaller selection or permitted compaction. Never silently remove critical constraints, truncate the current prompt or trigger a paid summary. Stream history search, compaction, fork, handoff, trace export and deletion in bounded batches.
- Keep text deltas in bounded chunks. Flush to storage incrementally, coalesce display updates, and let a slow subscriber resume by cursor. Apply backpressure to input when necessary. Retain a small independent control path for errors and cancellation. A slow viewer never forces a full transcript clone.
- For huge tool results, collect a bounded preview while the producer is running. Stream eligible detail to private storage with a total limit. If output keeps arriving, drain, truncate with a visible marker or cancel according to the operation's contract. Keep executed effects and exit status accurate. Never build a 500 MiB string just to return the first 32 KiB.
- Bound decoded pixels, row strides, decoder scratch, mask buffers and simultaneous thumbnail generations before touching full image data. Prefer range or subsampled decoding. Reject an unsupported oversized decode safely. Avoid base64 in the visible history. Count managed copies on future app hosts, including transient JNI transfers.
- Subagents, side questions and workflow calls share capacity. Pass references to allowed context and artifacts. Recheck access when resolving them. Keep parked children as small descriptors and revoke leases on stop. Account for separate MCP servers and external agents in a distinct host report. Never claim their private memory is constrained by the Rust pool.

## Delivery order

| Phase | Required extension |
| --- | --- |
| P03–P04 | Bounded file reads and tool previews, shared process budget, SQLite paging, eviction, configuration, failure behavior and first process measurements |
| P05–P07 | Bound provider metadata and competing requests, supervised job outputs and media decoders |
| P08–P11 | Stream context, retrieval and summaries. Keep side requests volatile. Bound MCP discovery, Rhai and plugin indexing. |
| P12–P13 | Enforce shared leases across agents and protocol connections. Bound replay to slow clients. |
| P14–P19 | Later app and host integration reuses the policy. Attribute UI and external process costs separately. Stream handoffs, remote pages and deferred artifacts. |
| P20 | Repeat the applicable acceptance scenarios per shipping configuration. Record observed peaks, data loss checks, failed cases and any reduced test scale. |
