# Delegate from an MCP client

[Coordinator](delegation.md) · [Rust interface](../agent-mcp/src/lib.rs) · [Client transport versions](mcp-client.md) · [Offline checks](14-offline-testing.md#p17-agent-mcp)

The optional Agent MCP server exposes seven scoped coordinator operations. A parent model is unnecessary. A trusted operator owns the scheduler and every approval. The Linux CLI uses a local Unix socket and a stdio connector. The Rust service can also attach to an authorized host stream. There is no public network listener, credential forwarding, HTTP bearer exchange or app service registration.

## Start the owner

Use the same approved [agent configuration](../examples/agents.json) as the child console. Review the account, provider, tool grants and price limits first. Replace example destinations with authorized endpoints only for separately authorized work. The offline test below needs no account.

```sh
cargo build --locked --offline --release -p antigem-cli --features agent-mcp
antigem agent-mcp serve PRIVATE ROOT CONFIG GRANT
```

Use an interactive terminal, a dedicated private directory with mode 0700, an approved project and separate user-owned 0600 configuration files outside it. Keep the private path short enough for a Unix socket. Add `acp-client` to the feature list only for separately reviewed ACP profiles. An application host can register [native adapters](native-adapters.md) with its own coordinator.

Copy the [example grant](../examples/agent-mcp.json) to GRANT. Choose a distinct principal and caller profile, allowed roles, methods, maximum children and expiry. The grant binds the execution host, original workspace and task tree. `ttl_ms` must be positive and at most 86400000. `limit_micros` is an additional ceiling in millionths of the configured currency. Unpriced work and unmediated targets are ineligible under a hard ceiling. Omit the optional ceiling only after accepting unknown external charges. The root and target budgets always apply.

Eligible roles must support non-operator invocation. The server refuses direct recursion into the caller profile, roles with descendants or agent tools and roles that could forward unreviewed MCP services. Model arguments cannot change the actor, account, ancestry, credentials, roles or budget. The same principal and profile in a given tree share the lifetime count of admitted children, receipts and spend across reconnects. Give unrelated callers distinct principals.

Review the printed grant and enter `serve` at the owner terminal. The printed connection file holds a fresh credential. Keep the file and its path private. The server does not display the credential. It authorizes one live connection at a time. Use a separate grant for a different principal.

## Connect another process

Configure the client to run the absolute path to the same executable with three arguments, `agent-mcp`, `connect` and the printed connection file. A generic stdio definition looks like this.

```json
{
  "command": "/absolute/path/to/antigem",
  "args": ["agent-mcp", "connect", "/private/directory/grant-REPLACE"],
  "env": []
}
```

The connector checks private files, socket ownership and peer UID. The host verifies a dedicated 256-bit capability before enabling JSON-RPC. A file grant is a bearer capability. Processes able to read it or control the same OS account may have access beyond these checks. Use only trusted executables under that account. Never pass the file contents in a tool argument, prompt, provider key or log. Use the in-process authorization API for host-managed isolation. No connector startup constitutes approval of a task.

The owner can answer `/mcp-pick TICKET TARGET` when the role requires a target, then `/mcp-approve TICKET` or `/mcp-deny TICKET` for the exact disclosure. Each new review waits up to 60 seconds. Child tool calls and provider uploads use the [ordinary child approvals](delegation.md). MCP has no administrative or approval method. A message claiming approval carries no authority.

## Tool and wire ledger

The pinned 2026-07-28 path uses `server/discover`, request metadata and complete results. The 2025-11-25 path requires `initialize` and `notifications/initialized`. Neither connection switches eras midstream. `tools/list` exposes the granted methods and allowed role IDs. `tools/call` accepts only the named operation and its strict input. Read portable JSON text from `content` or its equivalent data in `structuredContent.value`. Check `isError` first. Unknown or forbidden methods reveal no additional grants.

| Tool | Input | Visible result |
| --- | --- | --- |
| agents_list | Optional role | Allowed role ID, name and purpose. A single description includes availability. |
| agent_spawn | role, text, nonce and optional preferred target | One opaque child handle. A suggestion cannot override a pin. |
| agent_send | child, text, nonce | Queued message count. This is not proof of delivery to the model. |
| agent_status | child | State, error category, pending-effect flag and queue count |
| agent_wait | children, mode any or all, timeout_ms | Bounded statuses. Timeout or cancelling the wait does not cancel the child. |
| agent_result | child | Untrusted summary, risks, usage and outcome. No artifact bodies, transcript, native IDs or account data. |
| agent_cancel | child, nonce | Number of children asked to stop. Inspect final status before assuming the effect stopped. |

Mutations require a caller-stable nonce independent of the JSON-RPC ID. Retry a lost response with the original payload and nonce. Changed reuse fails. Never change the nonce to work around uncertainty. Wait accepts up to 32 different IDs and at most 600000 ms. A supplied progress token receives bounded start and end notifications. `notifications/cancelled` releases a pending request. Ownership, permission and budget restrictions apply equally when the host invokes Rust directly.

## Stop or recover

Use `/mcp-revoke` to withdraw the transport and keep direct owner controls available. With `cancel_on_disconnect` enabled, teardown requests cancellation of the caller's outstanding children. Otherwise preserve their status for reconnect. Expiry also caps the child deadline. Interrupting an unconfirmed effect leaves review. Use `exit` to stop the owning console. Normal shutdown removes its connection file and socket. A crash may leave unusable local files. Preserve PRIVATE and inspect the actual effects before resolving anything.

Append the original tree ID to the owner command to reopen the same tree. Issue a fresh grant for the same authorized identity to retrieve the existing receipt. A changed tree is a new scope. A restored, stopped tree may refuse new work. The trusted owner can inspect and reconcile children through normal console controls. There is no generic MCP resume tool.
