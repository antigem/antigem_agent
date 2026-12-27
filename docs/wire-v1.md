# Portable envelope version 1

The authoritative typed definitions live in [contract](../contract/src/lib.rs). [Replay input](../examples/replay.json) includes a complete send. The external ACP and MCP protocol versions are independent.

- Agree on an overlapping version range. Version 1 uses bounded UTF-8 JSON, at most 262,144 bytes per message or event page. A page contains at most 50 events. Artifacts travel separately by scoped handle and byte range.
- Opaque IDs are case-sensitive ASCII letters, digits, hyphen, underscore, colon or dot, 1–128 bytes. They are scoped to their owning authority and session. The host authenticates the actor separately. The wire cannot grant a capability.
- Every command includes schemaVersion, clientRequestId, expectedOwnerGeneration, threadId, sessionId, kind and payload. Current kinds are send, stop, decide and answer. Reject an unknown effectful command, malformed payload, stale owner or conflicting reuse of a submission ID. New optional display properties must not affect authorization.
- A receipt carries clientRequestId, runId, turnId, ownerGeneration, cursor and durable. Only a durable receipt retires a persistent queue entry. It cannot confirm acceptance by a provider. Identical sends recover the original receipt after binding checks. A read-only viewer can reattach without acquiring write ownership.
- The event fields are schemaVersion, ownerGeneration, threadId, sessionId, runId, turnId, seq, time, kind and payload. Optional correlation fields are parentRunId, requestAttemptId, callId and causeId. Time is UTC milliseconds since Unix epoch. Only seq determines authoritative order. An event retains its original generation on replay.
- An exclusive cursor identifies the last consumed event. Zero requests the beginning. Acknowledge only the offered cursor. Lost acknowledgments re-offer the same range. After an ownership change or retention gap, refresh the summary and attach under the new generation. DetailAvailable advances the cursor while preserving a separately addressable full record.
- Stopping during an unconfirmed effect can yield NeedsReview. Reconciliation appends an independent resolution and cannot issue the effect. Screen detachment is distinct from stop. The [safe Rust batch interface](../engine/src/host.rs) and [host transport prototype](../providers/src/host.rs) make no native ABI or device compatibility promise.

Preserve these meanings for the v1 fields. Use negotiation or a later schema when changing required fields or effect semantics.
