# Context, memory and side questions

[CLI](cli.md) · [Design](07-memory.md) · [Resource ceilings](16-memory-budget.md)

Use a private state directory and a durable coding session for history and learned memory. The command examples use `PRIVATE` and `ID` for the directory and session ID. Keep private inputs out of command arguments. Memory and policy edits use bounded JSON on standard input. Local CLI output, including JSON Lines exports, may be sensitive.

## Choose what to send

On resume the CLI offers `include` for selected earlier history or `fresh` for the current turn. Configured instructions, task text and permitted memory are independent of history. Before each transfer the inspector shows the fixed estimate, reserved output and margin, selected positions, omissions, memory versions and projected payload. Check the entire payload. A one-token-per-three-serialized-bytes estimate is approximate. Actual usage depends on the model.

```sh
antigem memory PRIVATE ID settings
antigem memory PRIVATE ID configure 0 < examples/context.json
antigem memory PRIVATE ID snapshot
antigem memory PRIVATE ID search-history wrapper
antigem memory PRIVATE ID read-message 12
antigem memory PRIVATE ID decisions
antigem memory PRIVATE ID changed-files
```

The revision after `configure` must match the version shown by `settings`. Supply a complete policy. Missing fields receive built-in defaults. The [sample](../examples/context.json) enables suggestions for the provider ID `custom`. The initial built-in mode is `off`. The optional `task` field is user-authored task text of at most 8 KiB. The Coding profile exposes history lookup tools only with `history_tools` enabled. Search, decisions and changed files accept an optional literal query followed by an exclusive message position. For an empty query pass `''`. Use the returned `before` cursor while `more` is true.

The selector protects fixed instructions, task text, the current request and current call/result pairs. It spends the remaining window on permitted memories, a valid summary and recent history. It includes historical tool outcomes as observations with their call identities. It excludes unresolved approvals, incomplete assistant records, provider-private state, unattached tool results, jobs and memory tool bodies. References identify oversized excerpts. Old file revisions can be stale. Use a fresh read before editing. A required source that is unavailable or too large blocks preparation. Narrow the selection or choose an appropriate profile before starting another turn.

### Compaction

```sh
antigem memory PRIVATE ID compact 40
antigem memory PRIVATE ID summary
antigem memory PRIVATE ID clear-summary confirm
```

The first command compacts an eligible range ending at message position 40 into a bounded extractive digest. Check the actual first and last positions, omissions and references. The original transcript stays available. The latest digest replaces the previous one. Modes are `off`, `manual`, `rolling` and `threshold`. The automatic modes compact older records when earlier history is selected and the number of unprocessed older rows reaches `roll_every` or `threshold_rows`. They use the local selector and make zero model calls. The history token ceiling includes the summary. Host limits on lookup rows and chunk size still apply.

## Review and maintain memories

```sh
antigem memory PRIVATE ID add receipt-1 < examples/memory-fact.json
antigem memory PRIVATE ID list
antigem memory PRIVATE ID search wrapper user
antigem memory PRIVATE ID show MEMORY_ID
antigem memory PRIVATE ID correct receipt-2 1 < revised.json
antigem memory PRIVATE ID review
antigem memory PRIVATE ID approve PROPOSAL
antigem memory PRIVATE ID edit PROPOSAL < revised.json
antigem memory PRIVATE ID refuse PROPOSAL
antigem memory PRIVATE ID export confirm
```

Use a new receipt for each distinct change. An exact retry reuses the receipt. A conflicting payload is refused. `correct` supplies the expected entry revision. The title identifies the same normalized key in the same scope. `show` includes the rendered observation and its provenance. Search uses local indexed terms and an optional source of `user`, `turn` or `extraction`. `review` optionally takes the last receipt as an exclusive cursor. Export streams eligible active entries.

| Mode | Behavior |
| --- | --- |
| `off` | No library access or extraction |
| `manual` | User-authored entries and explicit owner lookups |
| `read_only` | Permitted recall with no saves |
| `suggest` | Recall and reviewed proposals |
| `auto` | Same as suggest until `confirm_saves` is false. Only exact, non-sensitive, new session facts with eligible evidence can then qualify for automatic consolidation. The coding CLI still confirms model tool actions. |

Use `session`, `project_role`, `project`, `profile` or `user` in `scopes`. The owner and execution host always constrain the namespace. The project record comes from the bound root. Sharing a wider scope with another conversation requires enabling that scope there. `destinations` restricts automatic recall to the listed provider IDs. An empty list permits the bound provider. The entry exclusion list takes precedence. Categories are preference, convention, decision and reference. Memory has no effect on permission policy.

```sh
antigem memory PRIVATE ID pin MEMORY_ID VERSION
antigem memory PRIVATE ID unpin MEMORY_ID VERSION
antigem memory PRIVATE ID exclude MEMORY_ID VERSION PROVIDER
antigem memory PRIVATE ID allow MEMORY_ID VERSION PROVIDER
antigem memory PRIVATE ID merge MEMORY_ID VERSION OTHER_ID OTHER_VERSION confirm < merged.txt
antigem memory PRIVATE ID expire MEMORY_ID VERSION
antigem memory PRIVATE ID expire-due
antigem memory PRIVATE ID undo MEMORY_ID VERSION
antigem memory PRIVATE ID forget MEMORY_ID VERSION confirm
antigem memory PRIVATE ID disable-host confirm
antigem memory PRIVATE ID enable-host confirm
```

Use the current revision for every operation. `expires_ms` on a fact is an absolute Unix millisecond time. The policy can shorten it with `retention_ms`. An ordinary edit keeps one undo version. Undoing a new save removes it. A merge permanently retires its source. Forget discards the entry body, undo copy and outstanding proposals for that key. A tombstone prevents an old save from silently reappearing. Choose a new distinct key to record a new fact after forgetting. Scope-wide opt-out covers the current owner in this private database.

Correction or revocation invalidates dependent summaries, stale previews and automatic selection of the previous transcript range in chats that have seen the entry. An active dependent chain must stop and rebase. The separate session history, edit journal, inspector, prior forks, backups, terminal logs and accepted upstream requests have independent retention. Use session deletion and trace purging when needed. Session-scoped entries disappear with their source session. Wider scopes survive source deletion. Local forgetting cannot promise physical erasure of free database pages or upstream copies.

### Optional extraction and paid helpers

The Coding profile offers `memory_propose`, `memory_correct`, `memory_search` and `memory_get` according to the current mode. A model supplies evidence by message position, with 0 meaning the current committed user input. The store checks the actual source. A memory approval saves only the reviewed version. Declining it prevents silent re-extraction. A model may request forgetting through `memory_correct` with the ID, revision and `forget` set to true. Read the warning before approving.

With `extract` enabled, an idle coding resume can claim one eligible page of sufficiently old, completed user messages after consent. On Linux automatic extraction checks host power status. The local recognizer handles `Remember title: fact` and routes candidates through the same review checks. There is no resident worker. `extract-local confirm` explicitly processes one eligible page. A five-minute claim lets a crashed job retry from the last completed cursor.

```sh
antigem memory PRIVATE ID extract-local confirm
antigem memory PRIVATE ID extract HELPER_PROFILE
antigem memory PRIVATE ID summarize 40 HELPER_PROFILE
```

The last two commands each request one explicit model operation. Set a model, endpoint, account, output reserve, price, charge cap and recovery policy in the helper profile. Extraction requires consent, a permitted provider and the bound account. Summarization needs an enabled summary mode. Inspect the selected sources and the separate request, then type `send` only to authorize it. Review the result and type `save` to store a labeled summary or submit the proposed facts. Unsupported routes, missing prices, revoked access or exceeded caps block the operation. Credentials have a distinct operation scope.

## Ask a side question

```sh
antigem chat PROFILE --side SIDE_PROFILE
antigem code PROFILE ROOT PRIVATE --side SIDE_PROFILE
antigem resume PRIVATE ID PROFILE ROOT --side SIDE_PROFILE
```

An unauthenticated supported parent can also serve as the default side route. Authenticated routes require an explicitly selected side profile and their own credential prompt. Choose a route capable of a fresh tool-free request. Custom mappings, embeddings, aliases and request overlays are refused here. No main continuation is forwarded. Chat Completions and Responses request disabled storage. A provider or terminal may still retain information.

1. Enter `/btw Which file is involved?` at a message, transfer or approval prompt, or during generation. Review the snapshot point, separate model, cost and payload. Unfinished assistant output, pending proposals and uncommitted data are excluded.
2. Enter `/btw-send` to authorize this preview. The independent stream uses the shared memory, request-slot and charge budgets. No disk fallback is permitted. Use `/btw-wait`, `/btw-off` or `/btw-retry` for side recovery. Use `/btw-stop` to cancel and clear or `/btw-close` to dismiss. Remote work may still be billed after cancellation.
3. The panel expires after `side_ttl_s` seconds or disappears when the process exits. The side reply stays outside ordinary transcripts, hooks, inspector records, summaries and search.
4. In a durable coding session, use `/btw-select START END` for a UTF-8 byte range with an exclusive end. Review the resulting input. Use `/btw-main confirm` to queue it or `/btw-fork confirm` after the main turn ends to create a separate queued conversation. The selected excerpt becomes ordinary persistent input only after this choice. On resume, review the queue and then the provider transfer.

Use `side: false` to disable side questions in a session's JSON policy. Disable extraction separately. Existing owner-approved facts and ordinary manual context remain available according to the selected mode.
