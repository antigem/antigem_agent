# ACP v1 ledger · AntiGem as agent

[Server guide](acp-agent.md) · [Reverse role](acp-client-v1.md) · [Scenario coverage](14-offline-testing.md#p13-editor-checks)

The [wire constants](../acp/src/lib.rs) select protocol 1. The [independent workspace](../sim/acp-compat/Cargo.toml) pins agent-client-protocol-schema 1.26.1 and agent-client-protocol 5.10.0. See the v1 agent and client method tables in those locked sources. The production parser uses its own bounded JSON. The matrix identifies implemented paths and exclusions. Only the round trip named below used the SDK. No claim applies to a live editor or a different version.

| Obligation at the agent | Disposition and guard | Exercise |
| --- | --- | --- |
| Transport and lifecycle | One UTF-8 JSON-RPC 2.0 object per line, protocol-only stdout, 2 MiB line cap, 16 outstanding calls per direction, bounded writer, separate ID namespaces, clean EOF. Discard overlong frames. Stop on incomplete EOF. | [RPC tests](../acp/tests/rpc.rs), SDK |
| Initialization | One `initialize` per process. Return the supported v1 number. Omitted client capabilities grant nothing. Cancel requests by original ID with `$/cancel_request`. | standard, cancel |
| Authentication | `authenticate` by advertised host method, `auth/status`, `auth/status_update`, conditional `logout`. No editor-supplied credential, terminal sign-in, provider administration or quota service. | auth, expiry |
| Session creation and prompts | `session/new`, `session/prompt`, `session/cancel` and ordered `session/update`. Absolute single root, separate context, one active prompt per session. Terminal response carries stop reason. | SDK, standard, concurrent, cancel |
| History and controls | `session/load` replays before reply. `session/resume` skips replay. `session/list` uses scoped 20-row pages. `session/set_title`, `session/close`, optional `session/fork` and `session/delete`. No archive, status, exposed nested sessions, cursor fork or extra directories. | replay, concurrent, lost |
| Options | `session/options`, initial selects, `session/set_mode`, `session/set_config_option`, current mode and config notifications. Advertise only configured selects. Text system prompt append and separately provisioned override. No Boolean control. | replay, concurrent, standard |
| Content | Text and resource links without dereference. Embedded textual resources. Optional PNG/JPEG via a vision route, image tool artifacts on output. Exclude audio and binary resources. | standard, images |
| Commands and public updates | Available commands, public text, plan, usage when supplied, tool status, locations, diffs, terminal references and bounded output. No raw private reasoning or proprietary blocks. | refusal, interactive, files, SDK |
| Permissions | `session/request_permission` for a single proposed effect or disclosure. Validate choice, cancellation, time, host identity and policy. An answer grants no authority. | refusal, restricted, expiry, cancel |
| Client filesystem | `fs/read_text_file`, `fs/write_text_file` only after negotiation and provisioning. Retain at most 16 buffers of 24576 bytes per turn. Recheck path and revision. Unknown completion requires review. | files, stale, write-lost |
| Client terminal | `terminal/create`, `terminal/wait_for_exit`, `terminal/output`, `terminal/kill`, `terminal/release`. No freeform program arguments. | interactive, terminal-stop |
| Elicitation | `elicitation/create` form only. No URL mode or out-of-band completion. | interactive |
| MCP | Standard stdio declarations with host-pinned executable, digest, arguments, environment and directory. Optional HTTP declarations. Both require the MCP build and a pre-existing host grant. A reduced build without MCP refuses all servers and cannot claim the stdio transport. No SSE declaration or tunneled MCP. | stdio, mcp, standard |
| Errors | Standard parse, invalid request, unknown method, invalid params, internal and cancellation errors. Bounded host errors for authentication, missing resource, budget, busy, denial, stale revision, limits, unknown delivery, timeout, disconnect and provider failure. No raw upstream error. | [Fault codes](../acp/src/rpc.rs), lost, expiry, extensions |

## Optional extensions

Both parties must enable version 1 of the same key inside their respective capabilities’ `_meta`. Unknown methods return -32601. The ordinary v1 request path remains available.

| Key | Methods and scope | Without it |
| --- | --- | --- |
| `ai.antigem/inspector` | `_antigem/context/preview` returns bounded selection metadata. `_antigem/trace/read` accepts an exclusive `after` cursor and exposes selected attempt metadata for the open session. | Normal options and public updates |
| `ai.antigem/side` | `_antigem/side/ask` requires `sessionId`, `volatile:true` and a `question`. After reviewing the preview repeat with `approve` equal to the ticket and omit the question. `_antigem/side/cancel` withdraws it. One use, time and revision checks, no main write. | No side action |
| `ai.antigem/agents` | `_antigem/agents/list`, `_antigem/agents/control`, `_antigem/agents/update`. Coding mode only. Send `sessionId`, an `action` of spawn, send, status, wait, result or cancel and coordinator `arguments`. Preserve the nonce across retransmission. Approval and target choice stay separate. | No private child control |

The proposed catalog, raw artifact-range and checkpoint extensions are unavailable. An editor can retain material it receives, including volatile data. Use a trusted client.

## Version boundary

The v2 preview has no enabled entry point. A high version offer on the v1 initialization path receives the supported version 1. The client must accept that version or disconnect. There is no v2 authentication, streaming, cancellation or completion translation. Enabling a future version requires a separate negotiated path, method inventory and independent fixtures.

In the pinned schema's optional `unstable_protocol_v2` module, login and logout use `auth/login` and `auth/logout`. The prompt response identifies insertion with a message ID. Idle state can carry the eventual stop reason. Tool-call and terminal cancellation have separate methods. None of these are v1 delivery guarantees. A v1 JSON-RPC request ID correlates a reply on the current stream. After losing a prompt response inspect the original session before doing anything else.
