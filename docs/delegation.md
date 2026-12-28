# Delegation from the Rust CLI

[Model selection](08-agents.md) · [Coding CLI](cli.md) · [Offline verification](14-offline-testing.md#p12-child-sessions) · [Example roles](../examples/agents.json)

The optional `agents` feature adds a Linux console and coding-session tools. An API child runs in the current Rust process with its own engine, transcript, tool state and cancellation handle. The console does not need a parent model. It can inspect a route without starting a network request.

## Choose the targets

Use a project you control and a separate owner-only state directory. Keep the configuration file outside the project and every worktree. Start by copying the example to a private file. The example URLs use the reserved `.invalid` domain and the price of the illustration is a sample value. Replace these values with your own [profiles and prices](provider-guide.md) before using real endpoints.

```sh
mkdir -m 700 "$HOME/antigem-state"
install -m 600 examples/agents.json "$HOME/antigem-agents.json"
antigem agents "$HOME/antigem-state" "$PWD" "$HOME/antigem-agents.json"
```

In the console enter `/agents` to list roles or `/agents reviewer` to inspect candidate model IDs, price ceilings, hosts and exclusions. Try the following inputs separately. Each creates a new assignment preview.

```text
@reviewer Inspect likely error handling problems.
@explorer/writer Identify the entry point.
@implementer Prepare the smallest change to address the finding.
```

Inspect the task, exact recipient, grant scope, projected capabilities, snapshot, price and reason. The console displays an approval digest. Enter `/agent-start DIGEST` with the value printed for the selected task. For an always-ask role, enter `/agent-target ID` first. A locked pin can be overridden for one assignment only using `/agent-override ID` followed by a fresh review. A changed account, disabled target or missing capability cannot cause an automatic fallback from a pin.

Provider previews list the header name and scheme for credentials injected by the host. All registered credentials enter the redaction set before response decoding. The vault for the selected destination controls dispatch. Each transfer and effect that needs consent is shown under the child ID with an expiring decision ID. Review the complete preview and use `/agent-approve CHILD DECISION` or `/agent-deny CHILD DECISION`. For a nested picker use `/agent-choose CHILD DECISION TARGET` with one of the displayed IDs. Selecting a model does not approve a transfer. A model, queued message or child report has no authority to approve anything.

## Work alongside a parent

```sh
antigem code PROFILE ROOT PRIVATE --agents SETTINGS
antigem resume PRIVATE SESSION PROFILE ROOT --agents SETTINGS
```

Use a durable Coding profile. The same trusted console commands work at the message prompt and while the model runs. Mentions are interpreted only as terminal input. The parent model can propose `agents_list`, `agent_spawn`, `agent_status`, `agent_wait`, `agent_result`, `agent_send` and `agent_cancel` when its role scope permits. Each proposal follows the ordinary tool policy. Children are addressed by opaque IDs. A wait parks on progress notifications. Its timeout leaves the work intact. A child waiting on descendants releases its active slot.

| Input | Effect |
| --- | --- |
| `/agent-status` or `/agent-status CHILD` | Show the binding, usage, generation, state and outstanding effects. |
| `/agent-events AFTER` | Read at most 50 changes after a cursor. Start at zero. |
| `/agent-pending` | Review the current requests for a decision. |
| `/agent-send CHILD TEXT` | Queue an attributed message for an available request boundary. A finished report counts any undelivered messages. |
| `/agent-result CHILD` | Read the filtered outcome, summary, evidence, changed files, risks, artifact IDs and usage. A reference alone cannot read bytes. |
| `/agent-spend` | Inspect attempts, uploads, costs and holds by category and route. |
| `/agent-cancel CHILD` | Stop the selected branch and its descendants. Check the final receipts. |
| `/agent-spawning off` | Close admission and invalidate unconsumed previews. Existing status and cancellation remain available. |
| `/agent-spawning on` | Reopen admission if the pinned configuration permits it. |

`stop` ends the current console and requests cancellation. A normal parent completion waits for the remaining children while still accepting decisions. For unattended work supply a trusted host implementing the [coordinator interface](../agents/src/coordinator/mod.rs). There is no hidden model scheduler.

## Customize a role

The configuration contains `config` with a nonzero revision, a map of named targets, a map of roles and optional limits. The standalone console also accepts a top-level [policy](06-safety.md). A coding session uses its existing policy, including private paths, hooks and bounded-use rules. Use the same rules to reopen a tree. Review the [Rust definitions](../agents/src/selection.rs) for field types. Unknown settings fail closed.

- A target binds `host`, backend, exact profile revision, optional named worktree, limits and a rate bucket. The Linux terminal host ID is `desktop`. Credentials are prompted separately for each scope. Enter a credential handle in the profile, never an actual key. Explicit null is for a deliberately unauthenticated service.
- Set `select.mode` to `disabled`, `pinned`, `inherit`, `always_ask` or `pool`. Inheritance needs an exact configured copy of the source profile and host. List eligible IDs in `targets`. A pool uses saved order by default. Set `prefer` to `local`, `price` or `latency` for a deterministic preference. Latency uses the operator's rank. A suggestion can affect a pool only with `allow_suggestion` enabled.
- Choose `invocation` from `off`, `manual`, `ask` or `rules`. Supply exact `triggers` for rules. The host submits trusted events such as `review`, `after_edit`, `image`, `{"file_type":"rs"}` or `{"phase":"check"}`. Suggestions alone create no work. The console accepts a reviewed event using `/agent-rule {"trigger":"review","task":{"role":"reviewer","nonce":"review-7","text":"Review this change"}}`. A matching enabled same-recipient rule can start a job immediately. Provider requests retain their independent approvals.
- Set `instructions`, `source_ids`, `context_tokens`, approved provider overlay `settings` for supported sampling and reasoning fields, and a tool allowlist. An empty source list omits optional profile sources. The chosen profile still controls its own base text. Set `output` to `structured` to parse a model response with a string `summary` and arrays of strings `evidence` and `risks`. Give the model the corresponding format instruction. The host records actual changes independently of the response.
- Enable further delegation explicitly with `children` and selected agent tool names. Role loops, excessive depth, untrusted recursion and fan-out overflow are rejected. Optional MCP, workflows and images require their corresponding build features.
- `isolation` defaults to `read_only`. Use `serialized` for writes in the same root. For `worktree`, set the target's `isolated_workspace` to a name and give an absolute path in the top-level `worktrees` map. Supply an existing separate checkout with a Git marker. This does not certify repository ancestry. The executor checks root identity and uses revision-checked files. It neither creates nor merges nor deletes checkouts. Review changes against the destination and use a fresh read and an approved patch for any transfer. A concurrent edit requires a fresh review.

## Select context or services

A child starts with its own profile and the assignment. Use `/agent-plan` in a coding session for a more specific preview. Supply one JSON object on the same line. The nonce must identify only this assignment. This example assumes a role with history and memory enabled. Substitute an eligible history position, memory entry ID and revision from this session.

```text
/agent-plan {"role":"reviewer","nonce":"task-17","text":"Review this convention","context":{"messages":[3,8],"memories":{"example-entry":1}}}
```

The host reads only eligible complete messages in increasing order, rejects tool state, checks the current memory policy and expiry, and revalidates the snapshot before transfer. Refusals include a changed owner, a forgotten entry and a disallowed destination. A masked image edit uses `context.image` and optional `context.mask` with approved PNG artifact IDs owned by the parent. A dedicated image profile handles the operation. Returning an artifact ID does not share the corresponding bytes with the parent.

For a [package](packages.md), select its `role:NAME` key, enable it with `{"permission":"role","route":"reviewer"}` and set the reviewer's `package` to `{"qualified":"ALIAS/NAME/role:NAME","digest":"LOCK","workspace":false}`. The parent must have access to the same package scope. This imports untrusted prose only. The package's own model and tool hints cannot alter the role. Revoking or replacing the component invalidates an outstanding preview.

For [workflow mode](workflows.md), put a workflow policy under the role's `workflow` field. Include every required native step in the role’s `tools`. The child share may reduce data bytes and parallelism to fit the worker, scratch space and file tool leases. A program cannot broaden a child grant. Each authorized step consumes the child and root tool allowances. The owner sees each required step decision.

For [MCP](mcp-client.md), put a list of server definitions at the top-level `servers` and explicitly list permitted server IDs in each role’s `servers`. The child gets a separate catalog and session. The console prompts for any credential separately, followed by connection approval in the child. Each operation is gated again. A read-only role cannot mount a service with opaque or write grants. An external stdio process requires explicit unmediated trust and a review of the actual command. It is ineligible for bounded-cost work, context sharing or recursive delegation.

### Example of a restricted reviewer

Replace the `reviewer` role in the [example](../examples/agents.json) with the following object to allow inspection of one file or a search, either directly or within a structured workflow. It cannot change project files or use remote services.

```json
{
  "name": "Review source",
  "purpose": "Check the requested change for regressions",
  "instructions": "Cite the matching paths and explain the observed behavior.",
  "select": {"mode": "pinned", "target": "reader"},
  "targets": ["reader"],
  "invocation": "ask",
  "tools": ["read_file", "search"],
  "workflow": {
    "mode": "hybrid",
    "languages": ["structured"],
    "tools": ["read_file", "search"],
    "direct": ["read_file", "search"],
    "limits": {"steps": 6, "data_bytes": 1048576}
  },
  "max_requests": 3,
  "max_tools": 8,
  "retries": 0
}
```

The local service harness in [agents_services.py](../sim/agents_services.py) provides complete examples for a separate eager HTTP service, a selected checkout and an optional Rhai worker. All use synthetic data. To test them use the [offline commands](14-offline-testing.md#p12-child-sessions).

## Limits and recovery

The default tree allows two active children, one generation and four total children, within the host’s [resource ceilings](16-memory-budget.md). Edit `config.limits` to change `active`, `fanout`, `depth`, `descendants`, `waiters`, `timeout_ms`, `max_attempts` and `max_tools`. Per-role `max_requests`, `max_tools`, `retries` and `timeout_ms` can further restrict that tree. A retry stays on the same route. The host releases its network slot during backoff. A shared cooldown requires the same provider, origin, account and rate bucket. Set `bucket` only for known shared limits.

Prices are integer millionths of the configured currency. Use `limit_micros` and optionally `interactive_reserve` to protect the parent. A route or role can have a smaller `max_micros`. The accounting code holds a conservative amount including later tool continuations and retries. Unpriced targets are ineligible under a finite ceiling. An upstream bill may differ from an estimate. An overrun blocks further spending. The main and side panels and the coding image tools join the same tree when delegation is selected. The Rust accounting interface also separates summary, memory, embedding, title, image and hook charges. Those categories do not start automatic jobs.

The following commands affect the local operator across all trees sharing the private database.

```sh
antigem automatic PRIVATE status
antigem automatic PRIVATE block
antigem automatic PRIVATE unblock
```

Automatic calls require both an unblocked operator and `config.limits.allow_automatic`, which defaults to false. The switch cannot reverse an upload that has already left the host. The command `/agent-automatic block` is also available in the terminal.

SQLite schema v8 stores the tree, assignments, holds, receipts, progress and queued messages. A single local owner holds the tree lock. Save the tree ID shown at launch. Reopen on the same host with `antigem agents PRIVATE ROOT SETTINGS TREE`. An interrupted child enters review. A changed configuration keeps the old records visible while preventing fresh dispatch under changed rules.

1. Inspect `/agent-status`, `/agent-events 0`, `/agent-spend`, the relevant child session and any file, workflow or image receipts.
2. Use `/agent-resume CHILD GENERATION confirm` only for an eligible unsent top-level task with the same route and grants. Decisions expire on interruption. The original deadline and allowances still apply.
3. Reconcile outstanding operations at their destinations. Then `/agent-resolve CHILD CHARGE confirm` atomically records a partial outcome and closes an interrupted local child transcript without another upload. Use `none` for no pending upload, `unknown` to keep the uncertain ceiling or a confirmed integer amount. Use `/agent-close-reservation ID CHARGE confirm` for a separate reservation left by the previous owner. Never infer non-delivery from missing output.
4. Review any remaining work as a new assignment. Session deletion, tree retention, worktree files and upstream retention are separate concerns. The Rust host may call `Coordinator::forget` after closing callers, finishing every child and settling every hold.
