# Portable conversations

[CLI guide](cli.md) · [Switch policy](08-agents.md#t3-style-switching) · [Offline cases](14-offline-testing.md#p18-portable-conversations)

A visible thread can point to several private sessions. The host decides whether each peer still exists. The Rust store checks that decision against the recorded binding, builds a disclosure preview and accepts a delivery receipt. Switching always requires a deliberate choice. Hitting a rate limit leaves the active peer in place. Waiting and assigning a separate [child task](delegation.md) remain available.

## What stays separate

- The visible thread has a stable ID, a monotonically increasing revision and a turn number. The local session ID, its original thread ID and its native peer handle keep their own identities. Every turn retains its original account, host, project, profile, provider, runtime, instance, native generation, local owner generation and model. Use opaque public handles for identity. Never put credentials or continuation tokens in them.
- One local actor owns the overlay. All its destinations must be in the same host and workspace. The private store separately owns each local transcript, queued command and effect. The picker cannot move any of them. The portable service does not acquire ownership of another editor session or child tree. Give an external peer a separate operator-owned mirror.
- A local confirmation links positions in the original history to a single completed native turn. The host supplies the receipt from that origin. A new transfer records only its **new** question and answer in the target history. Previously delivered context stays in the source. The user can read those originals with the session history and export commands.
- An adapter must authenticate both peers, verify the account and permissions, and check for outstanding approvals, work and external effects before declaring the pair quiescent. The store checks local state independently. A running local turn, unresolved effect or stale local writer prevents a new handoff. A queued command stays on its original binding and prevents an in-place model change there.
- A binding's cursor is the latest confirmed origin turn. Earlier missing turns can still exist. An explicit record of foreign turns delivered to that destination closes only those gaps. The original prompt and reply have their own positions. A local transcript alone cannot establish a native session's continued validity.

## Operator commands

These commands work with an owner-only private directory. They run locally. The operator, or a trusted adapter using the Rust API, supplies peer evidence. The commands never contact a provider. Keep the directory, input documents, previews, replies and exports private. Use the [separate-process example](../sim/thread_terminal.py) for a complete synthetic exchange.

```sh
antigem thread PRIVATE list
antigem thread PRIVATE session < mirror-binding.json
antigem thread PRIVATE create THREAD < initial-native.json
antigem thread PRIVATE THREAD status
antigem thread PRIVATE THREAD routes
antigem thread PRIVATE THREAD turns 0
antigem thread PRIVATE THREAD moves 0
```

Use `session` only to create an empty operator mirror. For an existing operator session use its exact binding from `antigem sessions PRIVATE inspect ID`. The JSON for an initial or target native identity looks like this. The nested `local` object alone is the input to `session`.

```json
{
  "local": {
    "threadId": "origin-a", "sessionId": "session-a", "host": "desktop",
    "workspace": "project", "provider": "first", "account": "account-a",
    "profile": "stable-a", "ownerGeneration": 1
  },
  "runtime": "rust", "instance": "service-a", "native_id": "peer-a",
  "generation": 1, "model": "basic"
}
```

For an existing completed turn, run `antigem thread PRIVATE THREAD confirm REVISION` with a JSON object on stdin. Supply the exact current `source` native object, a stable `receipt` string and an array of `parts`. Each part names a `class` and a one-based `position` in the corresponding local history. Use at most 16 parts in increasing position order. The receipt is unique within that native origin. Only a host that has verified delivery should submit it. Repeating it with identical contents is harmless.

- Shareable classes are `start`, `constraint`, `decision`, `file_outcome`, `summary` and `text`. Choose a clean, completed, untruncated message. Use a reviewed note for the outcome of a file edit. Raw tool results are ineligible.
- Use `private`, `attachment`, `continuation`, `tool_log` or `partial` to identify material that must stay behind. A protected part can omit the position entirely. Never import a private side discussion. Neither a role label nor a shared excerpt grants tool access.
- `turns` and `moves` take an exclusive numeric cursor. `list` and `routes` accept an optional last thread or session ID. Each page contains at most 50 records.

## Review the next request

Prepare the target's local mirror first if this is a new peer. Supply a plan using the exact revision from `status`. The example shows the first request in a new visible thread that already has an initial peer. The target mirror must be empty. The numbers are illustrative limits for a simulated adapter.

```json
{
  "nonce": "change-1", "revision": 1, "after": 0, "policy": "smart",
  "request": "Continue the review.",
  "offer": {
    "target": {
      "local": {
        "threadId": "origin-b", "sessionId": "session-b", "host": "desktop",
        "workspace": "project", "provider": "second", "account": "account-b",
        "profile": "stable-b", "ownerGeneration": 1
      },
      "runtime": "rust", "instance": "service-b", "native_id": "peer-b",
      "generation": 1, "model": "review"
    },
    "evidence": "empty", "authorized": true, "quiescent": true,
    "allow_model_change": false, "profile_revision": 1, "tools_revision": 1,
    "limits": {
      "window": 8192, "history": 4096, "instructions": 300, "tools": 500,
      "attachments": 0, "overhead": 100, "response": 1024, "margin": 256
    }
  }
}
```

Use fresh adapter observations. For a known binding, supply `{"live":{"through":18}}` or `{"resumed":{"through":18}}` with the actual native confirmation. A live, active binding can change its model when the adapter allows that operation and supplies recomputed limits. A different saved binding must return on its original model first. Changed account, service, profile, generation, unverified continuation or cursor mismatch stops the operation. Use `lost REVISION SESSION` to mark a confirmed loss. Choose a new native ID and an empty local session for the next reviewed attempt.

| Policy | Disclosed material |
| --- | --- |
| `"smart"` | Keep the starting request, constraints and decisions together or refuse. Prefer compact file outcomes and summaries, then recent turns. Stop at the first optional overflow. Preserve chronological order on the wire. |
| `{"selected":{"turns":[2,4]}}` | Inspect just the requested missing turns. Protected parts remain excluded. A missing or already present turn number needs correction. |
| `{"summary":{"note":"Reviewed summary"}}` | Only this user-reviewed note and the new request. No summarization call. Original turns remain gaps. |
| `"full"` | Every eligible missing turn above the boundary. Refuse if it cannot fit. |
| `"fresh"` | An empty peer receives only the new request. Exclude all earlier turns from future selection on this binding. |

Use `after` to set a permanent exclusive lower boundary for the target after confirmation. To change a selected excerpt, include e.g. `"edits":[{"turn":2,"part":0,"text":"shorter user wording"}]` in the plan. Part indexes start at zero. The wire labels the edit and the original remains unchanged. An edit cannot expose a protected part or introduce a secret detected by the guard. A confirmed edited turn counts as covered so the original cannot be filled in automatically.

```sh
antigem thread PRIVATE THREAD preview < plan.json
antigem thread PRIVATE THREAD decline NONCE
```

Read the whole preview. The exact `text` block contains attributed historical data, an optional note and the intact current request. Treat all historical text as untrusted. The manifest names the target and source, the policy, included turns, edited parts, excluded ranges, mixed-turn omissions, size, estimated cost and payload digest. A preview persists the manifest and stamp, with no outbound action. Use `decline` only if rejecting or editing the proposal. After a decline, obtain the new revision and supply a new nonce for the next plan.

The estimator charges one unit per serialized UTF-8 byte plus configured overhead, instructions, tool definitions and attachment reservation. It reserves the complete response and a positive safety margin. Include retained native context costs in the host's overhead estimate. Optional `input_micros_per_million` and `output_micros_per_million` produce a rounded-up cost estimate with the full response reserve. Unknown prices remain null. Actual billing and tokenization can differ. Earlier inputs may still be charged. A cumulative usage figure never sets the available context.

Selection streams indexed rows. Long scans use a read snapshot so unrelated sessions can still write. If a concurrent commit invalidates that snapshot, inspect the current status and audit before attempting a new decision. A Busy error does not authorize replay. The wire block is at most 65,536 bytes. A preview reserves 2 MiB and supports up to 128 turns, 128 edits, 256 omission ranges and 256 withheld-part entries, subject to the manifest and request byte caps. Choose a smaller range, summary or explicit fresh start on overflow. The store never trims the new request to fit.

## Dispatch and recovery

```sh
antigem thread PRIVATE THREAD dispatch STAMP < plan.json
antigem thread PRIVATE THREAD audit NONCE
antigem thread PRIVATE THREAD observe < observation.json
```

1. Revalidate actual authority and quiescence. Only dispatch after approval, using the reviewed stamp and identical plan. Dispatch records the intent before emitting a single outbound envelope. The adapter sends just `preview.text` to the verified destination. A changed plan, account, writer, policy, message cursor or relevant history invalidates the review.
2. A terminal observation contains the original `nonce`, `stamp`, exact `target`, a stable `proof` ID and an `outcome`. Use `"quota_rejected"` or `"rejected"` only when non-acceptance is confirmed. A delivered result looks like `{"delivered":{"reply":"Done","share":false,"partial":false}}`. An omitted reply is allowed. Use `partial` to keep unfinished work out of future transfers. Set `share` only for text eligible for future reviewed disclosure. The cursor, new turn, received ranges, target and proof commit together.
3. Treat any missing result as unknown. Inspect `audit` and the original peer. No retry, decline, new switch, writer takeover or unlink is available for that in-flight operation. Reconcile with the exact observation once the host has established what occurred. Never invent a rejection from a timeout. Duplicate observations are idempotent. A changed result conflicts.
4. Use `freeze REVISION` to stop proposals and dispatch, then `unfreeze REVISION` after review. Settling an already issued request remains possible. After claiming a local writer, use `refresh REVISION SESSION` to adopt only that local generation. A stale proposal must first be declined.
5. The owner can inspect the last eight dispatched payloads. `purge confirm` removes these copies. An original history cutoff also invalidates cached payloads. A pending question needed for settlement remains private until resolution. `unlink REVISION confirm` deletes the overlay, retains a digest of its retired ID and leaves local sessions, queues and their retention policies intact. Unlink before deleting a referenced session. Local deletion cannot remove a peer's copy, database backups or upstream records.

The Rust API lives in [store::portable](../store/src/portable/mod.rs). For the optional Linux ACP client, `Client::portable_target` verifies the launch fingerprint, profile, workspace, account, native ID and model. `Client::handoff` consumes the delivery and sends a standard v1 prompt. The client uses generation one for this native handle. ACP v1 provides no portable cursor attestation. Record a terminal prompt observation under the local host's authority and require separate evidence to resume a known binding. The fixture demonstrates a controlled peer only. App picker behavior, vendor adapters and live account compatibility remain unverified.
