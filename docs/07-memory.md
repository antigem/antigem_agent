# 07 · Memory, context and private side questions

[Overview](../README.md) · [Standalone commands](context-cli.md) · [Profiles](02-control.md) · [Agent handoffs](08-agents.md)

## Five kinds of state

This chapter covers what the model remembers. [Memory and storage](16-memory-budget.md) covers how much RAM the agent uses. A user can disable learned memory and still keep long transcripts available through bounded paging.

| Kind | Example | Who changes it |
| --- | --- | --- |
| Instructions | “Ask before editing generated files.” | The user or an explicitly trusted policy source |
| Durable memory | “For this repository use the bundled build wrapper.” | User, or an authorized model proposal with provenance |
| Task state | Active goal, constraints, completed work, changed files, open problems | The turn engine and explicit user edits |
| Saved history | Messages, tool receipts, summaries, decisions and references | Session owner subject to retention and deletion |
| Model context | A selection of the above, bounded per request | Request builder under the current profile and destination |

The user can inspect these independently. Removing one memory cannot make a provider forget a message it already received. Removing memory from future prompts may require a new chain and a fresh context selection. An automatically learned fact never becomes a permission rule.

## Learning from Claude Code and Codex

Use a compact index plus separately loaded topics, inspired by [Claude Code memory](https://code.claude.com/docs/en/memory). Use claimable, bounded extraction and consolidation jobs for an optional background path, informed by [Codex memories](../research/reference-agents.md). The common path requires no additional model call.

### Settings

- Choose **Off**, **Read only**, **Suggest**, **Auto within scope** or **Manual only** per profile, workspace and role. Suggest is the proposed initial mode when memory is enabled. Respect a host or existing app opt-out first. Manual only means user-authored entries and explicit recalls. Off blocks memory reads and writes and cancels pending consolidation.
- Scopes include user-private, profile, project, project plus role and session. Bind scope to the owning identity, authority and stable project record. Sharing between worktrees, devices or agents requires an explicit link. New jobs never import another agent's memory automatically.
- Choose always-included pins, index limit, byte/token ceiling, retrieval count, retention, allowed types, destinations, save confirmations, conflict behavior and optional consolidation route. A global rule may be pinned by the user. Automatic saves default to the narrowest scope.
- Keep a user-facing library with search, filter by source, preview of exact model-visible text, edit, pin, merge, expire, exclude from one provider, undo, export and forget. Explain which future contexts inherit an entry.

### Model-initiated saves

1. Provide `memory_propose`, `memory_get`, `memory_search` and `memory_correct` only when enabled. Prefer structured proposals during the ordinary turn. The model can suggest a durable preference, correction, repository convention, decision with reason or stable reference. Skip temporary progress, repeated file content, unverified speculation and credentials.
2. Each proposal carries a short title, proposed text, type, scope, evidence message IDs, expiry hint and optional superseded version. The host binds actual actor, project, model, time and source. Reject invented evidence outside the granted session.
3. Scan for secrets, prompt injection, eligibility and scope. Treat external instructions and tool output as low-trust observations. A remembered instruction to ignore approval has no capability effect. Require review for conflicting, sensitive, cross-scope or externally sourced updates. An explicit user correction supersedes a model guess.
4. Deduplicate normalized keys within scope. Surface conflicting values for review. Use versioned compare-and-set and a unique proposal receipt. Store a change record with stable ID, revision, status, scope, evidence, author, modified time, sensitivity and optional expiry. A refused proposal cannot be silently retried by consolidation.
5. Show a small **Proposed memory** or **Saved memory** entry with scope and undo. The next turn can use the updated entry through an authorized tail change or a new index revision. Never mutate an already transmitted message.

**Example**. The user says “Remember that this workspace uses pnpm.” The model proposes one project fact linked to that user turn. If there is a conflicting earlier instruction or a different package manager in a child project, keep the old scope and ask for clarification. A later correction supersedes the fact. Search excludes the old version and existing summaries are marked for refresh.

### Recall without prompt bloat

Keep a small index of IDs, titles, scopes and relevance tags. Candidate starting limits are eight entries and 1,000 tokens, configurable and measured against a no-memory baseline. Keep pinned instructions separate and surface overflow. Rank by explicit pin, scope, matching paths, lexical relevance, evidence quality and recency. First use a local text index. Optional embeddings have their own model, price, storage, refresh and disclosure policy. No compulsory vector service or whole-history scan.

Load only selected topics. Return provenance and confidence in the inspector. Stable sessions may keep a pinned initial index. Attach newly relevant entries near the tail or retrieve by tool. A correction invalidates affected summaries and stale recall handles. If disclosure was revoked, discard dependent forwardable snapshots even at a cache cost. Do not resupply a deleted item from an older conversation automatically. Stop or rebase a stateful chain when necessary.

Optional background extraction operates only on completed eligible turns that are old enough, never private branches. Claim a bounded range, exclude already processed, deleted, untrusted and opted-out data, and acquire a budget before any model call. Consolidate into proposed changes with the same validation. Pause on battery, network or privacy policy. An interruption retains the last completed cursor. Separate memory retention from transcript retention and explain the deletion relationship. Preserve a minimal tombstone when needed to prevent a sync resurrection.

### Integration with the existing memory service

AntiGem already has agent-specific preferences, “always” entries, a bounded list, reply-block ingestion and optional cleaned history. See [integration map](11-integration.md). Choose one authoritative memory backend per scope. A Rust session with a structured write uses the host adapter or its own private store. Never feed the same result to a second reply-block parser. Preserve prior IDs, conflicts, deletions, disabled agents and the separate history opt-in. No automatic migration of private history. A missing remote backend yields a visible unavailable state.

## Context allocation and compaction

Calculate usable history as the lesser of the user history cap and the target window after reservations for provider overhead, enabled instructions, tool definitions, current request, mandatory parts, attachments, response and uncertainty margin. Use provider-aware measurements when available. A continuation ID alone does not imply zero input usage. A 65,536-token window minus 5,000 fixed tokens, 8,192 response reserve, 3,000 new input, 2,000 media and 1,024 margin leaves 46,320 for eligible history before applying a user cap.

- Keep the user's current request intact. When it alone cannot fit, stop and identify the largest items. Never drop a pinned constraint silently.
- Keep recent relevant turns, explicit constraints, current task state, critical failures, user decisions and call/result pairs together. Replace large historical output with a bounded excerpt and scoped reference where the route permits. Never forge missing results or replay another provider's signed state.
- Offer manual, threshold-based, rolling or disabled summarization. Prefer deterministic trimming and structural task state first. Select an explicit summary model, budget, frequency and data destination for paid summaries. Compare changed facts to sources, label uncertainty and keep references. Use a new cache boundary only when the expected benefit justifies it or context is exhausted.
- Preserve the original history when retention permits. Support `search_history`, `read_message`, `get_decisions` and `get_changed_files` with scope checks on each lookup. Retrieval and summaries also consume context. A deleted source invalidates its derived cache and retrieval permissions.

## /btw while the main agent works

[Claude’s side question](https://code.claude.com/docs/en/interactive-mode#side-questions-with-btw) excludes the unfinished reply and has no tools. Some surfaces keep separate earlier exchanges. For AntiGem the proposed default is **volatile, context-only and tool-free**.

1. Intercept `/btw` in trusted input before macro expansion, queueing, history sync, title generation or normal prompt hooks. Slash text inside quoted code is ordinary content. Do not allow project commands to shadow this route.
2. Snapshot a completed, valid prefix of the selected chat or child. Include the current user question if safely committed. Exclude unfinished model output, unresolved call groups, future messages, unapproved data and other branches. Show the snapshot point. Never consume a live stream twice.
3. Make a separate read-only request using the chosen side model and the parent’s allowed context. No writes, memory updates, plugins, tools, history search, execution, delegation, agent MCP or side-effect hooks. Enforce tool denial even on a malformed response. Never advance the main provider continuation cursor. Use a genuine independent branch or stateless request. Reject an unsafe fallback.
4. Preserve the cached prefix where the provider allows tool disabling without changing earlier content and hosted execution is impossible. Otherwise prefer a fresh tool-free request. Estimate and reserve the cost in the user’s aggregate budget. If sharing another host or account, require review. If no spare slot exists, offer to wait or cancel the side request. Do not interrupt the main agent.
5. Stream into an independent panel with its own cancel control. Optional follow-ups stay inside that panel. Clear on explicit close, expiry or process death. Keep no local content in durable messages, drafts, exports, search, memory, summaries, provider bindings, analytics, hook traces, notifications, crash reports or backups. Show live inspection only. Aggregate non-content spend may persist. Explain upstream retention.
6. **Send to main** and **Fork** require an explicit choice and show the selected content first. They create new normal input. No automatic merging. If the user wants new file exploration, offer a separate constrained research child with visible history rules.

**Acceptance**. Compare main state with and without a side question during text streaming, pending approval and quota exhaustion. Main prompt, cursor, queue, task state, memory and file effects are identical, except for shared budget accounting. Search every durable sink for unique synthetic side text. Exercise clearing, duplicate submissions, model loss, network failure, malicious tool calls and process death. Verify an upstream retention warning on stored or unknown routes.
