# 15 · API timeouts, retries and slow responses

[Provider adapters](03-providers.md) · [Profile controls](02-control.md) · [Recovery journal](01-core.md) · [A22 offline scenarios](../examples/offline-scenarios.md#api-recovery)

**Proposed for P02, P04 and P05.** A user should be able to keep a slow reasoning model running for several minutes, fail fast on a local gateway and give an image upload a longer deadline. A timeout by itself cannot tell the user whether an inference ran or a tool changed something. Keep that uncertainty visible.

## User controls

Provide one editable **Timeouts and retries** section in the CLI profile and later in AntiGem. Offer presets, a custom editor, a reset-to-inherited action, a preview of the maximum attempts and a local simulation with no network calls. Use the same schema on every host.

Apply the [normal profile precedence](02-control.md). Within each layer resolve broad defaults first, then provider instance, exact model and operation. Allow a conversation override or a change for one request. Distinguish chat, image generation, media transfer, background job status, model discovery, memory, summaries and side questions. Each subagent resolves its selected profile within the parent’s limits. Never let a child restart the root budget.

Display the effective value, its origin and any tighter host limit. Freeze settings for a logical request, including retries. A new provider profile revision affects the next request. **Stop**, **Wait longer once** and **Disable remaining retries** act on the active request. A change of account, host, model, payload or target URL requires a new reviewed operation.

### Proposed defaults for ordinary chat

| Control | Starting value | Behavior |
| --- | ---: | --- |
| Retry mode | Safe automatic | Choose Off, Ask before each retry or Safe automatic. Set separate choices for network failures, rate limits and transient provider failures. |
| Maximum retries | 1 | Additional attempts after the original. Zero means one original attempt and no resends. Show both numbers. |
| Connection timeout | 10 s | Bound DNS, connection and TLS setup together. Allow separate sublimits where observable. A pooled connection may skip setup. |
| Upload idle timeout | 30 s | Maximum gap in request-body write progress. A slow upload with progress is still subject to the attempt deadline. |
| First response timeout | 60 s | Time from sending the request body to receiving final response headers. An early error response ends this wait. |
| First event timeout | 90 s | Time from end of upload to the first useful provider event. Headers, pings and blank frames cannot reset this timer. |
| Stream idle timeout | 45 s | Maximum gap between useful events after the first. Text, valid tool argument deltas, supported media chunks and real provider progress count. |
| Slow response warning | 20 s | Notify once per stall, without cancelling. Offer Wait longer, Stop and Inspect. Allow this warning to be turned off. |
| Attempt timeout | 5 min | One complete attempt from starting connection through terminal response. Repeated tiny chunks cannot keep it alive forever. |
| Overall request timeout | 8 min | Shared across capacity waits, offline waits, auth refresh, attempts and backoff for this logical request. |
| Initial delay, multiplier, local cap | 1 s, 2×, 30 s | Choose fixed, linear or exponential delays. A server-mandated wait can exceed the local delay cap. |
| Jitter | Full | Randomize local delays to avoid synchronized bursts. Allow none or a chosen percentage. |
| Maximum automatic server wait | 90 s | For longer waits, stop automatic scheduling and show the next eligible time. Never send early to fit this limit. |
| When offline | Wait up to 30 s | Alternatives are fail immediately or wait for reconnection within the remaining deadline. No polling loop. |
| On partial response | Preserve and review | Prefer supported resume. Otherwise keep received text and show what a new request could repeat. |

Use durations with explicit units. Accept a nonnegative integer retry count. Reject negative, overflowing or invalid values. Missing settings inherit. For optional stage timers use an explicit Off choice rather than an ambiguous zero duration. Keep a finite overall bound. Validate all combinations against host limits and preview the earliest effective deadline. Requests queued for a separate turn or parked for user approval outside an active provider operation have their own deadlines.

Suggested presets are **No retries** for strict cost control, **Interactive** for chat, **Slow reasoning** for extended first-event and idle waits, and **Custom**. A long-running image job should return a job reference when supported. Poll that job under a separate bounded status policy rather than submitting the image prompt again.

## How the engine decides

One Rust policy owns the counters. Disable hidden automatic resends in transport or SDK layers, or make each resend observable and count it against the same allowance. An attempt starts when the engine starts a transport operation, even if connection setup fails before any bytes are sent. Track received and accepted provider requests separately. Acquiring a pool slot and waiting for network are waits. Auth refresh and receipt lookup have separate, bounded counters and share the overall deadline. Sending the original request again after refresh consumes a retry. A new model step after a tool result is a new logical request subject to the turn and tree limits.

Before scheduling another attempt, require **all** of the following:

1. The operation was provably never applied, or its semantics and the specific provider route guarantee a safe replay. For a paid POST, require clear non-acceptance or a documented and still-valid deduplication guarantee for the same request. HTTP status alone does not prove this. See [HTTP retry semantics](https://www.rfc-editor.org/rfc/rfc9110.html#section-9.2.2).
2. The failure class is enabled, the effective mode permits recovery and the user has approved if required. A new side effect or a changed payload can never be smuggled into a retry.
3. The request is still owned, not cancelled, and its grants, approved destination, credential binding and immutable input remain valid. Revalidate before dispatch, including after an offline wait.
4. Retry count, elapsed time, tree request limits, cost reservation and remaining deadline allow another attempt. Limits apply together. A parent or another child can consume shared capacity while this operation waits.

Prefer a confirmed receipt lookup or continuation over repeating a submission. Track logical request ID, distinct attempt IDs, redacted request fingerprint and supported idempotency key lifetime. Reuse the same key only for the same immutable operation within its documented scope. Without safe replay, offer **Check status** or an explicitly new request with a warning about duplicate work or charges. Do not label that action as safe recovery.

### Failure handling

| Observation | Proposed response |
| --- | --- |
| Temporary connection failure, no request sent | Retry within user settings. Permanent invalid address, certificate, proxy configuration or policy failure requires correction. |
| No network or network changes while waiting | Park one cancellable wait per eligible request. Coalesce host notifications. On reconnection, recheck deadlines, ownership and quota before dispatch. |
| 401 from an expired authorized session | If enabled, coalesce one authorized refresh per credential version. Recheck the retry allowance before any resend. Invalid credentials or failed refresh stop with an actionable error. |
| 403, bad model, malformed request, unsupported parameters, oversized context | Stop and explain the offending field. Offer review, compaction or a different user-selected model as a new request. Do not silently rewrite the prompt. |
| Temporary 429 | Honor the server cooldown for the affected rate bucket. Retry only when non-acceptance or safe replay is established. Show quota exhaustion or billing denial separately. |
| 408, 5xx, gateway disconnect, provider error inside HTTP 200 | Classify with the adapter’s error contract and delivery evidence. A transient error may still follow accepted work. Record unknown outcomes for review. |
| Slow response with progress | Show elapsed time and last progress. Continue within limits. Never start a parallel paid request to race the first one. |
| Only heartbeats, truncated stream or partial tool JSON | Expire the appropriate progress timer, retain permitted partial display data, discard incomplete executable arguments and reconcile the original response. |
| Request already accepted or external job created | Resume at a confirmed cursor or query status. Deduplicate repeated events, call IDs and final usage. A lost upload, edit or generation receipt never authorizes a blind repeat. |
| User stops, permissions change or budget runs out | Cancel pending timers and local transport. Prevent new dispatches and close stale approval handles. Surface any work that the server may still finish or bill. |

### Delays, accounting and recovery

For retry number **n** starting at 1, compute the local delay before jitter as the initial delay for fixed, initial × n for linear, or initial × multiplier raised to (n − 1) for exponential. Use saturating arithmetic, cap locally, then apply the chosen jitter. Full jitter samples between zero and that capped delay. Apply a small scheduler floor to prevent busy loops.

Parse [Retry-After](https://www.rfc-editor.org/rfc/rfc9110.html#section-10.2.3) as seconds or an HTTP date. Use a validated provider clock reference when available. Ignore malformed or expired hints and record the reason. The wait is at least the maximum of the local delay, the valid server hint and the applicable shared cooldown. [429 responses](https://www.rfc-editor.org/rfc/rfc6585.html#section-4) may omit a hint. Never shrink a server wait by applying jitter or the local cap afterward. If it exceeds the automatic wait limit or leaves no time for a retry, do not enqueue a resend.

Share cooldowns among children only for the same provider, origin, account and documented rate-limit bucket. Do not block unrelated accounts. Release network slots while waiting. Resume fairly with bounded concurrency. Keep one scheduled wakeup per waiting operation, use the host’s asynchronous runtime and avoid periodic wakeups on an idle phone.

Persist the attempt count, wait reason, receipt, next eligible time, remaining overall allowance and budget reservation in the owning journal when persistence is allowed. Use monotonic timers while running. On restart account conservatively for elapsed time. When a deadline or server outcome cannot be reconstructed, ask for review. Never reset a retry budget by reopening a chat. Side questions retain their volatile content policy and are discarded on restart.

Reserve budget before dispatch. Keep unresolved charges visible and reconcile usage once per confirmed provider operation. Never charge a local timer as a model request. Distinguish inferred, reported and unknown cost. Record the effective limits, timeout stage, elapsed time, sanitized error, delivery evidence, retry reason, countdown and final disposition in the inspector.

## Example of a custom policy

The following settings illustrate a slow reasoning profile. They are local engine controls and must not appear as extra fields in the provider JSON.

```toml
[provider_instance.company-gateway.recovery]
mode = "safe_automatic"
max_retries = 2
connect_timeout_ms = 10000
upload_idle_timeout_ms = 30000
headers_timeout_ms = 120000
first_event_timeout_ms = 180000
stream_idle_timeout_ms = 90000
slow_warning_ms = 30000
attempt_timeout_ms = 600000
overall_timeout_ms = 900000
backoff = "exponential"
initial_delay_ms = 1000
multiplier = 2
max_delay_ms = 30000
jitter = "full"
max_auto_server_wait_ms = 90000
offline_wait_ms = 30000
on_network_error = "inherit"
on_rate_limit = "inherit"
on_provider_error = "ask"
on_partial = "resume_or_review"
```

With this profile, two retries mean **at most three attempts in 15 minutes**, including all waits. The second attempt has no right to a fresh 15-minute allowance. If the first attempt returns a temporary, explicitly rejected 429 with a 12-second delay, show the next eligible attempt and a cancel action. If the next attempt starts producing text and then stalls, preserve the text. The remaining retry does not override uncertain delivery.
