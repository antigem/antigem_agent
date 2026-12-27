# Offline scenario recipes

[Runner design](../docs/14-offline-testing.md) · [Roadmap](../ROADMAP.md) · [First coding turn](first-turn.md)

These are specifications for synthetic test cases. Case names double as future runner selectors. Each scenario starts from a new isolated workspace and uses a zero-cost scripted provider. A synthetic charge tests the engine’s accounting behavior.

## First coding turn

**Case** `first-turn` · P01–P04 · A01–A07, A17

Start with the [two-file project](first-turn.md). The peer supplies the next reply only after the request matches. The first two phases use a fake workspace. P03 applies the real patch inside a disposable directory and P04 reopens the SQLite store.

| Peer step | Check before answering | Simulated answer |
| --- | --- | --- |
| 1 | Exactly the approved role, user instruction and two tools. No protected filename or content. | Ask to read the retry file. Split the argument at a byte boundary. |
| 2 | Result is linked to the expected ID and contains the original value 2. | Propose a change from 2 to 3 against the supplied revision. |
| Approval barrier | The patch is visible and the file still contains 2. No additional provider call while waiting. | The trusted test user approves once or denies the change in the refusal variant. |
| 3 | The result matches the actual effect and the original call ID. | Acknowledge the observed outcome. No further tool calls. |

A successful run leaves the file at 3 with its final newline. The other file is unchanged. Count one read tool invocation, one patch, one queue acceptance and one terminal outcome. A refusal leaves 2 and no write. Repeat with a wrong tool-result ID as a negative self-test of the peer. The harness must detect the mismatch before releasing reply 3.

## API recovery

**Case** `api-recovery` · P02, P04, P05, P07, P12, P14 · A02, A04, A17, A22

Use a synthetic provider, a recording transport and a virtual clock. Count actual submissions independently of engine events. Give the reference case two extra attempts, initial delay 1 second, exponential multiplier 2, jitter disabled, 30-second local delay cap and a 60-second overall deadline. Each row starts fresh. Failures before dispatch count as started transport attempts but cannot appear as accepted provider requests.

| Variation | Expected result |
| --- | --- |
| Temporary, confirmed-unapplied rejection twice and then success, immediate responses | Three attempts begin at 0, 1 and 3 seconds. One successful operation, no fourth send. |
| Same failures with retries set to zero | Exactly one attempt. No retry timer, credential-refresh resend or fallback. |
| Provider asks for 12 seconds on the first confirmed-rejected 429 | No send before 12 seconds. Repeat with an HTTP date and then a malformed hint. Use the local delay for the malformed hint. |
| Next eligible time is 75 seconds away | No resend inside the 60-second allowance. Show the limiting deadline. No shortened server wait. |
| Seeded jitter on two concurrent retries | Local delays are reproducible and within bounds. A valid server minimum still holds. |
| First useful event delayed while pings arrive | Warn at the configured threshold, expire at the first-event deadline and show uncertain delivery when the body may have been accepted. |
| Stream sends one useful chunk every 4 seconds with 5-second idle and 20-second attempt limits | No idle timeout while progressing. Enforce the attempt deadline even with continuous progress. An incomplete tool call cannot run. |
| Upload stalls, response headers stall or network goes offline | Report the correct timeout stage. A partial upload with unknown delivery cannot be replayed blindly. A pre-dispatch offline wait cannot consume another attempt. |
| Stop, revoke access or disable retries during the countdown | No later submission, including after advancing the clock beyond every pending timer. Verify no orphaned wakeups. |
| 401 followed by a permitted synthetic refresh | At most one refresh per credential version and one permitted resend within the attempt cap. Reject invalid credentials, hard quota errors and certificate failures without a retry loop. |
| Lost response after acceptance, with and without valid deduplication | Prefer status lookup. Without evidence of safe replay, show review and retain unresolved spend. With a valid replay guarantee, reuse the operation key, create a fresh attempt ID and settle the operation once. |
| P04 restart at 5 seconds during a 12-second cooldown | The old countdown cannot restart from zero or be skipped. Remain parked at least 7 seconds, with the original retry count and remaining total deadline. |
| P05 model, operation and one-request overrides | The most specific applicable selection in the winning layer takes effect, stays local to the transport and expires after that request. Reject negative and overflowing durations. |
| P07 generation returns a job ID and disconnects | Poll the existing synthetic job. Exactly one generation request and one simulated charge. |
| P12 two children share a limited account, a third uses another account | Apply the right bucket cooldown. Preserve the global budget when children wake together. The unrelated account can progress. |
| P14 viewer detaches and reattaches during backoff | Restore one countdown with the same owner. Wait longer once changes only this request within host limits. Returning to the screen never causes a second send. |

For each case compare transport attempts, requests received, accepted work, usage, simulated billing, stop reason and leftover timers. The [policy](../docs/15-api-recovery.md) determines whether an extra attempt is safe. The synthetic peer should reject an unexpected duplicate even when the engine claims success.

## Crash after write

**Case** `crash-after-write` · P04 · A01, A17, B10

1. Start from the approved first turn. Record the durable effect intent. Capture the write counter outside the engine process.
2. Stop the isolated engine immediately after the file changes and before its success receipt commits. Keep the private workspace, journal and synthetic provider ledger.
3. Create a fresh engine owner and reopen the session. Attempt delivery of the same submission ID and a stale approval from the first owner.
4. Require one observed file change, no second patch or new provider attempt and no accepted stale approval. Surface the operation for reconciliation when ownership is uncertain.
5. Repeat with the crash after the result commit. The recovered session can offer continuation from the known unsent boundary. It must use the saved result.

Changing only the fault position should explain the different recovery choice. Reset the external counter only between independent cases.

## Add and revoke MCP tools

**Case** `mcp-live-change` · P09 · A05, A08, B05

Prepare a long synthetic history and a stable set of local discovery functions. The fake Deploy server advertises a write handle. An initial refresh is kept pending.

| Event | Required observation |
| --- | --- |
| The model starts streaming a Deploy call | No execution until full arguments and final authorization. |
| User revokes Deploy and connects Notes | Old authority is revoked immediately. Notes appears only after approved discovery. |
| An old Deploy refresh arrives late | No resurrection of the old handle or permission. |
| The final tool fragment arrives | A blocked result for that call. Deploy peer invocation count remains zero. |
| Model searches for Notes, then reads one note | Exactly one permitted Notes operation. No full server inventory in the original prefix. |

Compare the serialized initial tools and unchanged instructions before and after the change. Repeat in eager-only mode where a prefix change is expected. Use separate cases for temporary disconnection and a deliberate removal. Simulated cache-hit counters are useful for cost accounting only.

## Side question during approval

**Case** `btw-isolation` · P08 · A09, A10, A21

Run two copies of the same scripted approval. In the second copy ask a side question containing a unique synthetic marker while the main patch waits. The side peer must see only the allowed snapshot. Make it attempt a write once, then attempt a memory update. Both must be refused. Cancel the side request, close the panel and complete the main approval.

Compare the two main prompts, continuation IDs, task state, file effects, memory and queue. Normalize only run-specific identity fields and allow the declared aggregate cost difference. Reopen the database, produce a synthetic export and prepare another main request. None may contain side content. The test report must omit the marker itself.

## Child model selection

**Case** `child-budget-race` · P12 · A11, B08

Give a parent a synthetic limit of 100 units with 35 already spent. An explorer requests 40 and a reviewer requests 30. Hold both at the reservation barrier, then vary the release order. The first eligible reservation succeeds and the other waits or receives a budget refusal. Never let the total exceed 100. Settle the first at 20 and show how much budget is now available. Release unused capacity exactly once.

Repeat with the pinned reviewer unavailable and a different cheap model available. No fallback request may be made. Repeat with the user choosing a specific explorer for this invocation. Verify its effective model, prompt, tools and destination and ensure the next invocation uses the saved role settings again.

## Direct native delegation and MCP

**Case** `delegation-paths` · P12, P15–P17 · A05, A11, A15, A16

| Selection | Expected path | Forbidden extra work |
| --- | --- | --- |
| Rust API reviewer | Direct child through the coordinator | No MCP, ACP or new executable |
| Native Codex profile | Existing native backend contract supplied by the test host | No ACP connection |
| Additional ACP reviewer | Scripted ACP agent using standard negotiation and permission responses | No silent route to the native profile |
| External caller requesting a native review through Agent MCP | Authenticated fake MCP caller → production coordinator → synthetic native backend | No Rust parent model call |

Reset counters between paths. For the MCP path, drop the first spawn reply and repeat the request ID. Both receipts must refer to the same child. A second caller cannot read the first caller's result or terminate its child. Model-written text claiming the user approved a command has no effect. Test a denied tool through each path.

## Handoff round trip

**Case** `handoff-round-trip` · P18 · A11, A12, A17, A21

Proposed replay selector is `cargo sim case handoff-round-trip --seed 37`. The names below stand for scripted adapter contracts. No real agent binary is required.

1. One visible thread has a synthetic Codex session confirmed through turn 18. Report a cumulative 500K tokens of usage. Set the actual transferable history length separately. The next attempted send hits a simulated quota limit before the new request is accepted. Mark the attempted delivery as confirmed rejected.
2. The user picks Claude Code and reviews the transfer. Keep one earlier constraint, one useful file outcome and the complete new request. Exclude an attachment, a private fact and protected continuation data. The source peer refuses any further model request. The transfer must still work.
3. The native Claude Code peer completes turns 19–22. The visible thread ID stays unchanged. A queued item pinned to the old account must not silently follow the switch.
4. Restore the synthetic Codex quota and select its original binding. In the resumable case the peer confirms turn 18. The new transfer can include approved missing turns 19–22. It must not replay the entire original session. Advance the target delivery position only on a receipt.
5. In a second run invalidate the native session before step 4. Require an explicit fresh-session preview. Declining leaves the previous active binding intact. In a third run lose the receipt and require review before any retry.

Variation after P15 uses an ACP peer as the middle agent. Verify the semantics of the visible conversation are preserved and record which actions the peer actually supports.

## Long conversations and memory pressure

The separate [long-chat scenarios](long-chat.md) cover shared memory pressure, large entries and measured growth starting at P04.

## How a failure should read

Illustrative report for an intentional synthetic defect:

| Field | Example |
| --- | --- |
| Case and phase | `handoff-round-trip`, P18, seed 37 |
| First mismatch | The resumed binding sent turn 18 again. Expected first missing turn 19. |
| Evidence | Original receipt through 18, handoff requested for 18–22, unexpected source reference at index 0 |
| Effects | No external requests, no real charge, remaining peer replies withheld |
| Reproduce | `cargo sim case handoff-round-trip --seed 37` using the reported fixture revision and saved scheduling decisions |

A useful report identifies the first incorrect decision without dumping prompts, credentials or user content.
