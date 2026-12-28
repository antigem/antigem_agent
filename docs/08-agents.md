# 08 · Subagents, model selection and same-chat switching

[Overview](../README.md) · [Linux delegation guide](delegation.md) · [T3 Code research](../research/reference-agents.md) · [Protocols](10-protocols.md)

## Three different user actions

| Action | Main conversation | New authority or context |
| --- | --- | --- |
| Ask a side question | Parent keeps working. No new main turn. | [Volatile /btw](07-memory.md) sees a bounded snapshot and has no tools. |
| Delegate a task | Parent stays responsible. A report returns. | A child has its own context, model, run, progress, budget and constrained tools. |
| Change who replies | Finish or reconcile the current turn, then label the new primary. | A reusable native session, a model update or a reviewed portable handoff. |

A unified timeline can hold all three without treating each as a message to the current provider. A UI may select the next provider without paying for a routing model. Automatic primary switching is off by default.

## Role definitions and exact routing

A role has a stable ID, name, purpose, own instructions and independently enabled sources. Configure provider instance, account, model ID and revision, reasoning, sampling, context allowance, tool mode, MCP servers, memory scope, output structure, host, workspace isolation, allowed children, stop policy, cost and retry cap. Ship editable Explorer, Implementer, Reviewer and Image specialist examples. Each is an ordinary profile reference plus explicit restrictions.

| Choice | Behavior |
| --- | --- |
| Disabled | Remove this role and its spawn route. A model cannot recreate it through an alias. |
| Always ask | Show matching targets on every invocation, including the suggested choice and expected data transfer. |
| Pinned | Use the exact approved binding. If unavailable or incompatible, stop and offer choices. |
| Inherit | Resolve the parent’s effective binding at spawn. Do not follow a later parent change. |
| Allowed pool | User supplies an ordered list with host, account and price ceilings. Choose the first eligible target by default. Optional deterministic rules may prefer speed, locality or cost with a displayed reason. |
| User selects once | A trusted mention or picker chooses one eligible target for this task. If a pin is locked, only the owner can authorize a visible one-time override. |

Offer **manual only**, **ask before each delegation**, **allow matching rules** or **off**. Let the user choose exactly when a role is offered or invoked. Example rules include an explicit review request, a user-confirmed post-edit review, a particular file type, an image operation or a scheduled task phase. Keep suggestions separate from execution. Rules never call a hidden classifier unless separately enabled. A model may request a role and preferred model, but it cannot enlarge the eligible pool.

### Deterministic selection

1. Atomically snapshot user intent, source binding, applicable policy and role revisions. Validate the requested task and ensure it is not another side question or an untrusted control message.
2. Enumerate targets within the user's role settings. Reject unavailable accounts, unsupported required tools or modalities, inaccessible hosts, prohibited workspace data, exceeding quotas and incompatible privacy or isolation. Do not silently omit a required tool.
3. Enforce hard locks and **always ask** first. Resolve an authorized one-time user choice next, then the configured role rule. Permit model suggestions only within the allowed pool when the user enabled that option. Break equal scores by saved order and stable target ID. Show the actual resolution with exclusions.
4. Preview exact assignment, selected history and attachments, permissions, workspace, estimate, destination and return policy. Cross-provider or host disclosure must be covered by explicit grants. A choice of model alone is insufficient.
5. Reserve capacity and spend atomically under the root task. Only now allocate a child ID. Pin the resolved binding for retries and messages. A fallback to a different binding is a new authorized decision, never an implicit retry.

Apply analogous routing choices to compaction, memory extraction, image generation, embeddings, title generation and any model-backed hook. A **no extra model calls** switch disables automatic auxiliary jobs. Display attempted usage separately for each category.

## Coordinator

Expose one operation contract for Rust calls, app requests and a permission-limited MCP facade. It must work without loading a Rust model session. Start with an in-process executor for Rust profiles. Allow AntiGem's host to supply its existing native integrations. Later add an ACP adapter. A delegated call goes to exactly one coordinator owner. If the app is absent, standalone Rust can coordinate local API profiles and configured ACP peers. An external CLI launched directly requires its own trust decision.

| Operation | Result and guarantees |
| --- | --- |
| List and describe | Only visible roles and targets, capabilities, costs and availability reasons with no secrets. |
| Spawn | Idempotent child receipt for one assignment, scope and parent nonce. Supports background or wait-for-report. |
| Send and steer | Address an owned run. Preserve source attribution. Queue or reject when live steering is unavailable. |
| Status, subscribe, wait one/all/any | Cursor-based events or parked waits with timeout. No polling model calls. A timeout is separate from cancellation. |
| Get result | Structured outcome, summary, evidence, changed files, pending risks, referenced artifacts and usage. Large bodies require separate access. |
| Cancel and resume | Cascade cancellation by default. Reconcile side effects before retry. Resume only with confirmed native continuity and grants. |
| Approve | Trusted UI or host authority only. Name the requesting child, ancestors, tool and destination. No model-facing “approve” operation. |

Use one tree budget, bounded concurrency, maximum fan-out and depth, total descendants, elapsed time and per-route limits. Suggested phone defaults are one active child on constrained hardware, otherwise two, one generation and four total children. User-adjustable within host restrictions. Avoid cycles by tracking the authoritative root ID and lineage across API, MCP and ACP. For callers that cannot propagate trusted lineage, disable recursive delegation. Release parent worker slots while parked. Prevent children exhausting all interactive capacity.

Children use an isolated prompt and transcript by default. Permit a task-only assignment, selected context, a filtered snapshot or a native fork when supported and reviewed. Do not inherit the parent’s hidden scratch state, unrestricted credentials or raw tool cache. The child may report references to committed changes. The parent receives a filtered report and can request more. Never treat a child report as a user approval.

### Workspace collisions

Parallel read-only children can share snapshots. For writing roles choose a named isolated worktree, a host-supported overlay or serialized edits with revision checks. Never create or delete a worktree silently. Track uncommitted user changes and open editor revisions. Gate merges with a diff and conflict review. If the destination changed, stop and rebase the proposed patch. On cancellation retain recoverable artifacts, report surviving processes and never delete user work automatically.

External providers may start their own subagents. Represent these as reported activity with explicit available actions. Do not promise the same budget enforcement or cancellation as an AntiGem-owned child. For strict policies require reliable containment and disable opaque execution otherwise.

## T3-style switching

See the [standalone implementation and review commands](portable.md).

Use a stable **thread ID** with a sequence of attributed turns, alongside one or more **native bindings**. Each binding stores runtime, host, profile, account, project, provider instance, native session and generation, last confirmed delivery cursor, context boundary, omitted ranges and continuation validity. Bind every turn and queued item to the selected destination. A later picker change cannot redirect work already accepted.

| Evidence | Transition |
| --- | --- |
| Same binding and compatible selection | Reuse as-is. |
| Adapter confirms an in-place model switch | Change model at the next turn. Recompute context and tool constraints. |
| Native session exists and exact identity can resume | Restart if needed and supply only authorized missing activity. |
| Different agent or no safe native resume | Create a new session with reviewed portable context. |
| Missing access, uncertain active effects or unsupported transition | Preserve the current session. Explain the blocker and offer safe choices. |

Derive this decision as a pure function, modeled on [T3’s switch policy and cursor filtering](../research/reference-agents.md). Persist a pending transition with source and destination IDs. Transfer only after the user accepts the preview. Advance the target cursor only on the applicable provider receipt. If delivery is uncertain, record it and stop replay. Avoid switching away from an unresolved edit, approval or unsupervised background process.

### Example • Codex → Claude Code → Codex

1. Codex reaches a usage limit. A cumulative 500K tokens is a billing observation. Compute the actual eligible history and remaining space. Keep partial work labeled. No additional Codex response is needed.
2. Offer wait, delegate a self-contained task, or switch. Preview the Claude Code account, host, model, selected content, omissions, expected tokens and costs. Offer **Full** when eligible material fits, **Smart**, **Summary only** and **Fresh**. Allow inspection and edits before transfer.
3. Smart selection reserves room for the new prompt, attachments, response, instructions, tools and a margin. Include explicit constraints, starting request, important decisions, unresolved effects, compact changed-file references and recent messages. Use the local store if a summary is unavailable. Never send raw private reasoning, secrets, full terminal logs, prior attachments or original tool-call state automatically.
4. Claude receives attributed portable text or a supported structured history format. Offer retrieval handles only for material the user allowed to be retrieved. Omitted for budget and prohibited by privacy are different states.
5. On return, revalidate Codex native state. If its last confirmed cursor is turn 18 and Claude handled 19–22, consider 19–22 plus any permitted gaps. Never assume a local transcript proves native continuation. If Codex cannot resume, show a fresh transfer instead. A short transfer may still incur provider charges for earlier input.

**Acceptance**. Exercise explicit mention versus a pin, two competing children reserving the last budget, a disconnected remote child, revocation during an approval, a child attempting to delegate back to an ancestor, history transfer after quota exhaustion, profile rename, native session loss and return after a compressed handoff. No child or queued message silently changes its destination.
