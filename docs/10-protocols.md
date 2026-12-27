# 10 · ACP, MCP and native integration

[Overview](../README.md) · [Orchestrator](08-agents.md) · [App map](11-integration.md)

## Four protocol roles

| Role | Caller and purpose | Proposed implementation |
| --- | --- | --- |
| AntiGem Agent as ACP agent | An editor starts a Rust coding session. | Optional `antigem-agent --acp` stdio entry point using the same engine and store as the CLI. |
| AntiGem as ACP client | The app selects an external agent directly, or a parent delegates to it. | A host-level client independent of the Rust model loop. Reuse its connections and capability registry across entry points where safe. |
| AntiGem Agent as MCP client | Rust discovers and uses selected services. | [Tool catalog and capability checks](04-mcp-cache.md), local in-process handlers, authorized stdio or HTTP. |
| Agent MCP server | Another agent asks AntiGem to run a child. | A narrow authenticated facade over the same coordinator. Prefer an in-process endpoint in the owning host. |

Existing Codex, Claude Code, Antigravity, OpenCode and DeepSeek Harness integrations remain selectable through their current paths. A separately configured ACP profile for one of these is a distinct target. Never silently change which one owns a chat.

## Ownership decision

The [P00 host split](../DECISIONS.md#accepted-p00-decisions) distinguishes standalone execution from app-managed execution. Keep a single semantic client contract in both.

- **Standalone Rust project**. Implement both ACP roles as optional Rust modules. The CLI can use other ACP agents without the app. Compile the external-process client out of an embedded Android build that receives this service from AntiGem. Share protocol fixtures and reuse the Rust client on suitable hosts if practical.
- **AntiGem-managed hosts**. The existing Go bridge owns launch environment, workspace routing, external process lifetime and remote policy. Resolve external-agent credentials through authorized host services. Kotlin presents the controls. Evaluate integrating the Rust client as a reusable library against an independent Go adapter. A library reduces protocol duplication but introduces native build, ABI and cross-platform deployment costs. A Go adapter fits a Kotlin-free headless host but must pass the same compatibility fixtures. Select the protocol implementation at P15. Keep one active owner for each session.

A pure Rust embedding may delegate through a host port even if ACP is compiled out. An app-only user can choose an ACP profile without any API key for AntiGem Agent. A local API session never launches an ACP client unless the user invokes one.

## Standard ACP first

Pin a numbered [ACP v1](https://agentclientprotocol.com/protocol/v1/overview) schema revision and compatible [Rust SDK](https://agentclientprotocol.com/libraries/rust) when implementation starts. Record every required and optional client and agent obligation in separate ledgers. Compare [v2 preview](https://agentclientprotocol.com/protocol/v2/migration) behind an opt-in version boundary. Do not mix authentication, cancellation, prompt completion or session messages across versions.

| Area | Serving AntiGem Agent | Connecting to another agent |
| --- | --- | --- |
| [Transport](https://agentclientprotocol.com/protocol/v1/transports) | Protocol-only stdout, bounded framing, sanitized diagnostics on stderr, clean exit on EOF. | Review exact executable, args, working directory and environment before launch. Limit buffers, isolate stderr, detect process death and cancel orphaned pending requests. |
| [Initialization](https://agentclientprotocol.com/protocol/v1/initialization) | Report only implemented, provisioned capabilities. Do not require AntiGem extensions. | Negotiate version and mutually supported features before invoking. Explain auth and host requirements. |
| [Sessions](https://agentclientprotocol.com/protocol/v1/session-setup) | New, load with required replay, and supported list, resume, fork, rename, close or delete actions when defined by the pinned schema. | Bind native session to stable profile, account, project and host. Replay idempotently. A readable transcript may remain when native resume is unavailable. |
| [Prompt lifecycle](https://agentclientprotocol.com/protocol/v1/prompt-turn) | Accept supported content blocks, stream ordered updates, expose public reasoning where available, handle cancellation and emit the correct final response. | Keep UI updates distinct from acceptance and completion. On cancel answer pending permission requests appropriately and process permitted late updates. |
| [Tools and permissions](https://agentclientprotocol.com/protocol/v1/tool-calls) | Project plans, call progress, selected outputs, diffs, references, approvals and outcomes. | Map IDs exactly. Show acting agent, workspace, choices and pending effects. No default yes on disconnect. |
| Client services | Request only authorized client filesystem, terminal and interactive facilities. Provide a reviewed alternative when unavailable. | Implement advertised services on the correct execution host. Limit path access, output bytes and process lifetime. |
| [Config controls](https://agentclientprotocol.com/protocol/v1/session-config-options) and commands | Publish supported models, modes, reasoning and slash operations. Respect client support for each control type. | Render new supported options by ID and advertised type. Update after accepted changes. No hardcoded vendor list. |
| MCP pass-through | Treat incoming server configurations as executable or network access requests, with explicit review. | Pass only selected reachable services and scoped credentials. Never share all app servers. Show unsupported transports. |

Continue the full checklist for errors, optional capabilities, notifications, terminal cleanup, media, auth expiry, approvals, elicitation, missing capabilities, pagination and concurrent connections. A protocol conformance claim and a claim about a particular agent/profile/host are separate. A native launch flag or vendor-only feature does not become a standard ACP capability.

## Optional AntiGem extensions

Use [ACP extensibility](https://agentclientprotocol.com/protocol/v1/extensibility) only for behavior without a suitable standard mapping. Under v1 advertise a versioned capability in the appropriate `_meta`, for example `ai.antigem/inspector` with version 1. Custom methods start with an underscore. Names here are proposals, not published protocol methods. Require both feature negotiation and an authorized caller. Disable these controls by default for unknown editors.

| Proposed method | Scope and result | Standard fallback |
| --- | --- | --- |
| `_antigem/context/preview` | Session-scoped sanitized source list, model, omissions, byte/token estimates and preview revision | Show normal prompt and standard controls. |
| `_antigem/trace/read` | Authorized page of redacted attempt events, receipts and usage, with cursor and retention status | Normal tool updates and reported usage. |
| `_antigem/agents/list`, `_antigem/agents/control` | Scoped child projection and permitted actions with expected revision, idempotency ID and explicit intent | Read standard subagent activity where available. |
| `_antigem/side/ask`, `_antigem/side/cancel` | Volatile side channel with request ID, no main session writes. Only if the client can honor retention. | Disable action on incapable clients. Never forward as a normal turn silently. |
| `_antigem/catalog/diff` | Filtered changed IDs, availability, schema revisions and cache impact. | Refresh supported session options. |
| `_antigem/artifacts/read` | Bounded authorized ranges for a session-owned artifact handle | Standard media blocks or supported resource references. |
| `_antigem/checkpoints/preview` | Sanitized affected paths, conflicts and restoration feasibility | Display a normal diff. Restoring requires trusted host action. |

Use typed errors for unsupported version, unrecognized method, forbidden scope, expired handle, stale origin, invalid shape and resource limit. Follow JSON-RPC and ACP unknown-method rules. Reject required unsupported extensions. Ignore optional unknown metadata where allowed. Keep private host APIs such as raw vault access, unrestricted traces, platform permissions and administration out of ACP. The embedded app gets the native event API, avoiding ACP serialization for internal operations.

## Agent MCP

Expose only authorized methods such as `agents_list`, `agent_spawn`, `agent_send`, `agent_status`, `agent_wait`, `agent_result` and `agent_cancel`. Add `agent_resume` only when native continuity is proven. Discover by role and capability. Use an opaque child handle, bounded result, progress where supported and an idempotency ID for mutating calls. Never accept requester identity solely from model-supplied parameters.

- Bind the authenticated transport to principal, host, project, profile, parent run, allowed child roles, budget and expiry. Do not reuse the provider API credential. If using a remote MCP endpoint, validate intended audience and grants. Keep internal controls private. Follow [MCP security guidance](https://modelcontextprotocol.io/specification/latest/basic/security_best_practices).
- An existing CLI can call this server if configured and authorized. The coordinator resolves the child through the native adapter first when that is the chosen target. A Rust model invokes the same operations directly. No MCP round trip for a built-in API child.
- `agent_wait` parks a bounded wait. Client disconnect releases wait resources. Let the owner’s policy determine whether a running task must stop. Uncertain stop gets a reconciliation record. Scope status and result reads to authorized principals.
- Deny passing MCP credentials onward or spawning a recursive copy of the parent server. Do not expose direct grants, approval spoofing, admin commands or other sessions’ transcripts. Browser, device and remote actions always require their own grants.

**Acceptance**. Connect a minimal standard client to AntiGem with every extension off. Connect an extension-aware client with only preview approved. Run an external agent from the app with the Rust engine unloaded. Run a Rust-only CLI with a configured ACP child. Route a synthetic external MCP caller to a native child, then repeat with expired authorization and a lost reply. Require one owned child, no recursive parent and no leaked data.
