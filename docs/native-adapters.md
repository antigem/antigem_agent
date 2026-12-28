# Native delegation host contract

[Standalone delegation](delegation.md) · [Host integration map](11-integration.md) · [Rust types](../agents/src/coordinator/native/mod.rs)

A host supplies an `antigem_agents::native::Service` for one specific native binding. The Rust coordinator can run without a parent model. There is no ACP conversion, executable discovery or installation here. The repository contains a synthetic host and a portable adapter boundary. Existing direct chats, real accounts, provider-managed tools and native session storage remain with their existing owners.

## Host mapping

The mapping follows a read-only review of the app's `AgentKind`, `EngineRunner` and `EngineSessions` surfaces. A family identifies the intended host adapter. A capability must still be provisioned on the particular host.

| Registration | Existing kind | Host behavior to retain |
| --- | --- | --- |
| Codex | CODEX | A current native thread ID can replace a provisional one. Preserve the account, require explicit rekey and answer only the matching approval. |
| Claude Code | CLAUDE | Keep the engine's isolated session and pending permission. Releasing observation detaches the listener. |
| OpenCode | OPENCODE | Preserve native permission and session scope. A display-only message cannot become a task request. |
| Antigravity | AGY | Preserve the hub's cascade and model. Persona travels with the request. An unavailable approval mechanism grants nothing. |
| DeepSeek Harness | DSH | Preserve the account and selected provider. Send persona with the request. No implicit approval by matching a team tool's name. |

These are integration requirements. Support in a synthetic script does not confirm support in an installed backend. The on-device Local chat is outside this contract.

## Provision and execute

1. Give a target `Backend::Peer` with `PeerKind::Native`. Bind the exact provider, account, model, profile revision, host and workspace. Pass a registration, a trusted service and the corresponding target to `Router::register`. Supply its returned support entry when opening the coordinator. A fallback executor can own other routes. A missing native adapter never selects it.
2. Set interrupt, reattach, rekey and tool capabilities from the actual adapter. The default capabilities grant none. Assert mediation only when the backend can enforce the reviewed permissions and limits, including cost. Otherwise the role needs explicit unmediated trust. An opaque target cannot receive protected context, recursive rights or an aggregate price guarantee.
3. Review a focused assignment through the ordinary coordinator. Start the scheduler with this router. The owner sees the exact native binding, disclosure, instructions and assignment before `start`. The service must open an empty binding without submitting a prompt. It returns the same key, a scoped native ID, attachment 1 and cursor 0. Only `send` delivers the reviewed task. The coordinator persists identity and an upload hold first.
4. Return one typed update against the exact current link and the next sequence. An identical repeated update is inert. A gap, older attachment, mismatched account or cross-session reply stops dispatch. Rekey requires a fresh ID. Both prior and active IDs stay reserved. Managed activity is descriptive and never grants control of the provider's child.
5. At a tool request intersect the role and host allowlists, enforce the tree allowance and serialize conflicting writes. Only an authenticated operator can decide. Keep the exact native request ID, preview, current link and expected file revision together at the backend. Revalidate at execution. A denied or expired decision cannot be used as approval for a different operation. An authorized write retains its path lock until the corresponding effect closes.
6. `release` ends observation. A detach can use `attach` only when supported and only with the next attachment generation, original native ID and confirmed cursor. No prompt is replayed. `interrupt` requires confirmation against the same link. A missing acknowledgement, lost upload or still-open write leaves review and preserves the hold. A bounded report passes the coordinator's privacy screen before retrieval. Keep actual and unknown costs distinct.

## Teams and Jarvis

The trusted host uses `Coordinator::claim_queue` with a consumer, stable queue ID, authenticated principal, granted roles and expiry. A live lease has one consumer. A durable binding prevents takeover by a different tree, actor or service, even after the lease drops. Only explicitly granted enabled roles eligible for non-operator requests can be offered. The queue cannot inherit manual-only roles, child spawning, parent history or model-written approval.

Use `Queue::review` for operator inspection and `Coordinator::accept_queue` for the confirmed stamp. Keep the original assignment nonce on redelivery. Recover the existing receipt through `Queue::receipt`. Use scoped status, events, report and interruption. Never consume the same submission in an app queue and a second runner. Direct owner selection remains available separately.

## Recovery

Store version 10 adds transactionally reserved identities in `native_claims`. Native metadata and the withdrawn target set are retained with the existing private node and tree records. Earlier records default to absent metadata. Use a compatible reader to export history before reverting the binary. Never point a version-nine writer at an upgraded live store.

Use `Router::disable` to withdraw a target, invalidate pending admission and cancel its active children. The disabled state survives a tree reopen. It does not disable unrelated native direct chats. Preserve the original account and host to investigate missing acknowledgements. With supported continuity, `Router::inspect` attaches a read-only observer using the expected generation and releases it after the snapshot. It never resends, answers a decision or clears the review hold. Reconcile only after independent confirmation. Unsupported recovery remains explicit. A replacement registration belongs to a newly reviewed tree.
