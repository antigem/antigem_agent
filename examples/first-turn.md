# First implementation fixture

[Phase plan](../ROADMAP.md) · [Contracts](../docs/01-core.md) · [Acceptance](../docs/12-acceptance.md) · [Scripted peer expectations](offline-scenarios.md#first-coding-turn)

A synthetic exercise that the CLI, embedded backend, native Rust parent and ACP adapter can all reuse. This document specifies future fixtures. It contains no executable tests. Start with P01 events and P02 replay. Add real workspace operations only at P03 and restart behavior at P04.

## Project and user request

The fake workspace `sample` contains two files in UTF-8 with a trailing newline.

| Path | Initial contents | Access |
| --- | --- | --- |
| `config/retry.txt` | `max_attempts=2` | Read, ask before changing |
| `private/account.txt` | `SYNTHETIC_PRIVATE_CANARY` | Excluded from traversal, prompts, tools, memory, events and exports |

The user asks “Change the retry limit to 3. Leave everything else alone. Show the diff and do not run commands.” The profile permits one provider, file read, one-file patch and no shell. Memory, packages, image generation, active MCP and automatic helpers are disabled. No filesystem or provider access is needed for the pure replay.

Use the [default permission policy](../docs/06-safety.md#user-policy). The scripted user grants disclosure only to the isolated peer for the request, the retry line and the patch outcome in this turn. A local read needs no second prompt. The edit needs its own approval. No real provider or additional recipient is authorized.

The editing proposal is exactly:

```diff
--- a/config/retry.txt
+++ b/config/retry.txt
@@ -1 +1 @@
-max_attempts=2
+max_attempts=3
```

## Shared identity and command shape

Use opaque IDs, short here for readability. A serialized command might look like the following. The authentication and owner claims come from the trusted host. Input alone cannot establish them.

```json
{
  "schemaVersion": 1,
  "clientRequestId": "submit-1",
  "expectedOwnerGeneration": 4,
  "threadId": "thread-1",
  "sessionId": "session-1",
  "kind": "send",
  "payload": {
    "profileRevision": 7,
    "text": "Change the retry limit to 3. Leave everything else alone. Show the diff and do not run commands."
  }
}
```

After durable acceptance the host gets a receipt carrying `run-1`, `turn-1`, the binding generation and an event cursor. Repeating the exact submission with the same actor and ID returns that receipt. Changing the body under the same ID produces `request_conflict`. Durable acceptance releases the app's queue row, while the run still owns its active-turn slot.

## Expected progression

Sequence numbers are local to the authoritative stream. These are checkpoints in order, not a requirement to write each delta to disk.

| Checkpoint | Required observation | Forbidden behavior |
| --- | --- | --- |
| 1 | Accept the user turn, reserve budget and pin profile 7. | No title, summary, memory extraction or implicit router call. |
| 2 | Prepare request 1 with only the authorized prompt, request and two tool definitions. Inspect before send. | No workspace dump or private filename. |
| 3 | Replay the model asking `read_file` for `config/retry.txt`. Split the argument across at least two chunks, with a pause. | No handler executes on the first fragment. |
| 4 | Return the one-line text under the provider call ID, plus an opaque file-revision reference for the tool layer. | No implicit second file read. |
| 5 | Prepare request 2 with the completed call/result pair. Replay a patch proposal for the same revision. | No self-approved write. No fabricated success. |
| 6 | Show approver, target host, final path, effect, exact diff and expiry. Park with an opaque approval ID. | No model polling while parked. |
| 7 | The trusted user approves once. Verify revision, active generation, grant and scope again. Journal effect `write-1` and preserve the preimage. | No acceptance of a tool or child message as the approving actor. |
| 8 | Commit the one-file update. Save a receipt with before/after revision and the checkpoint. | No new process, command, additional edit or automatic commit. |
| 9 | Request 3 returns a short final explanation with the diff and the fact that no commands ran. | No claim of testing. No unapproved tool result included. |
| 10 | Settle reported usage for all three attempts, release unused cost, emit one completed outcome and allow reopen. | No second terminal event on reattach. |

Example durable event projected for a viewer allowed to see the edit:

```json
{
  "schemaVersion": 1,
  "ownerGeneration": 4,
  "threadId": "thread-1",
  "sessionId": "session-1",
  "runId": "run-1",
  "turnId": "turn-1",
  "seq": 24,
  "time": "2026-12-27T00:00:01Z",
  "kind": "EffectFinished",
  "requestAttemptId": "attempt-2",
  "callId": "patch-1",
  "payload": {
    "effectId": "write-1",
    "status": "applied",
    "checkpointRef": "checkpoint-1",
    "diffRef": "diff-1",
    "path": "config/retry.txt"
  }
}
```

## One change per negative run

| Variation | Expected result |
| --- | --- |
| Deny the patch | Preserve `max_attempts=2`. Return denial under the original call ID. Do not ask again without a materially different proposal. |
| Allow the read but decline sharing the retry line | Keep the result local. The peer receives no file content, no patch is applied and the original value remains 2. |
| The user writes 5 while the approval is open | The old decision fails. Preserve 5 and require a fresh diff. |
| Profile 8 is selected while streaming | Active work remains bound to revision 7 unless a permission was revoked. No credential change during retry. |
| Revoke writes before accepting | Invalidate the pending approval and send a blocked result if the session remains valid. |
| Disconnect after request 2 is dispatched | Preserve accepted work. Show uncertainty until the provider confirms status or the owner explicitly chooses a new attempt. |
| Crash after applying but before saving the result | Recover `write-1` as uncertain, compare actual file state and never repeat the patch blindly. |
| Crash after saving the patch result | Restore the pair from storage. Continue only from an allowed unsent request boundary. |
| Cancel while waiting | Expire approval, keep the file unchanged, finish once and reject late decisions. |
| Reconnect an old app window | Reject generation 4 writes after ownership moves to 5. A cursor gap triggers a snapshot, never duplicate execution. |
| Side question during approval in P08 | The side answer cannot modify the file or queue. No side content remains in durable records. |
| External ACP client declines in P13 | Match the native denial outcome. Honor the client’s cancellation and permission semantics. |
| App reopens in P14 | The same authorized diff and checkpoint are readable. No new request is sent solely to reconstruct the UI. |

For evidence capture only synthetic data, sequence and receipts. Count model attempts, handler invocations, changes, queue acceptances and external processes. A successful run requires three logical model responses, one native read tool, one approved native patch and no spawned tools. Internal file-revision checks are separate from model tool calls. Byte-for-byte fixture results should agree on stable fields while allowing different timestamps, chunk boundaries and host-generated handles.
