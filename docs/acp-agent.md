# Use the Linux ACP agent

[Protocol roles](10-protocols.md) · [Agent ledger](acp-agent-v1.md) · [Client ledger](acp-client-v1.md) · [Offline fixtures](14-offline-testing.md#p13-editor-checks)

Use a trusted local editor and a separate private directory for each trust boundary. Stdio represents the editor principal. Anyone who controls the editor can submit requests, read its history and answer its permission prompts. Keep this command off shared sockets.

```sh
cargo build --locked --offline --release -p antigem-cli --features acp-agent
target/release/antigem --acp PRIVATE ROOT SETTINGS
```

Give the editor the executable and four separate arguments. Use absolute paths. PRIVATE must already exist, be user-owned with mode 0700 and be disjoint from ROOT. Use a private local filesystem. SETTINGS is an owner-only regular JSON file outside ROOT with no symlink or second hard link. Copy the [example](../examples/acp.json) there and set its mode to 0600. The example names a hypothetical local endpoint. It starts no model. Use the following three newline-delimited JSON objects in order, waiting for each response. Replace the example directory with the canonical ROOT and the last session ID with the one returned by the second request.

```jsonl
{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":1,"clientCapabilities":{}}}
{"jsonrpc":"2.0","id":2,"method":"session/new","params":{"cwd":"/example/project","mcpServers":[]}}
{"jsonrpc":"2.0","id":3,"method":"session/prompt","params":{"sessionId":"returned-id","prompt":[{"type":"text","text":"/status"}]}}
```

Read session updates alongside replies. The exact commands `/help`, `/status` and `/context` run locally and enter history. A normal prompt needs a configured [provider](provider-guide.md). Each upload presents a new review. Disconnect, timeout, malformed choices and an old permission ID cannot grant approval. End input cleanly after receiving the last response.

## Host settings

- Keep `id` stable per editor principal. Each entry in `models` has a name, a full [profile](cli.md) and optional `reasoning` map from option ID to a list of reviewed profile overlays. All routes must share profile ID, provider, account and preset. Select by key with `default_model`. A model change resets reasoning. A changed configuration fingerprint prevents old sessions from resuming under different authority. Preserve the previous settings for recovery.
- A profile credential is a handle. Before `authenticate` with method ID `host`, supply its value in PRIVATE as `credential-HANDLE`, mode 0600, without a link. Use `credential-mcp-SERVER` for a provisioned MCP credential. A login provisions the enabled handles together. With `require_login` alone the operation is an explicit activation step. It cannot authenticate an untrusted process. Logout or expiry clears open sessions and cancels work. The default `auth_ttl_ms` is 3600000. Reauthenticate and load or resume explicitly.
- Defaults are four open sessions, 16 provider steps per prompt and 60000 ms per approval. Use `max_sessions`, `max_requests` and `approval_ms` to adjust them within 1–32, 1–128 and 10–300000 respectively. [Policy](policy-guide.md) deadlines can shorten a grant. Native rule counts are shared across sessions and children of this loaded agent. They reset on process restart.
- Optional `services` flags default to false. Set `fork`, `delete`, `system_prompt` and `override_prompt` independently where allowed. Override requires system prompts. The blank preset excludes editor instructions. A supplied system prompt needs an explicit supported mode and text content. A local plan requires review. Enable `ask_user` only for a trusted client supporting form elicitation.
- Set `client_read` to request a client buffer by absolute path. Enable `client_write` only alongside read. Each callback uses the original workspace and a reviewed proposal. The patch needs a recent same-turn buffer revision and a single unambiguous substitution. A fresh comparison precedes replacement. **ACP v1 cannot atomically compare and write**. Another editor can change the buffer during that gap. Keep writes disabled where this is unacceptable. Disk tools operate separately. Check unsaved work before approving either path.
- To permit a client program, add an entry such as `"terminals":{"check":{"executable":"/opt/example/check","arguments":["--summary"],"timeout_ms":30000}}` inside `services`. The client runs it with its own privileges. This path offers no sandbox or executable digest guarantee. Output is limited to 16384 bytes. The agent requests kill on interruption and release for each known terminal. After a broken connection check the actual client and its descendants.
- Optional `images` contains a [media profile](media.md) in `profile` and an optional vision model ID in `vision`. Match actions to the configured format. Image input requires vision, supported PNG or JPEG and a separate review. A normalized artifact stays local. A description enters the main request. Generation and edits have their own reviews. Check pending charges at the original provider.
- Use `servers` for [approved MCP definitions](mcp-client.md). The editor can select exact configured stdio declarations or HTTP endpoints without supplied headers. Only host-held credentials are eligible. Reject unprovisioned servers, changed arguments, duplicate identities, OAuth handoff and unsupported transports. Review connection and operation separately. A trusted process can act outside mediated limits.
- `services.inspector`, `services.side` and `services.agent_control` also require matching client metadata. Agent control needs a [coordinator configuration](delegation.md) in `agents`. The extensions and their fallback are listed in the [agent ledger](acp-agent-v1.md). Enable side requests only when the editor can keep them out of logs and history.

## Interruption and recovery

Stop the affected editor process. Use the original settings and workspace. The owner can claim the idle binding or recover an interrupted run, collect a private export and inspect its current cursor. Keep exports private. Check the editor, disk and original service before recording a conclusion.

```sh
antigem acp-recover PRIVATE ROOT SETTINGS ID inspect
antigem acp-recover PRIVATE ROOT SETTINGS ID export
antigem acp-recover PRIVATE ROOT SETTINGS ID resolve CURSOR applied
```

Use `not-applied` for confirmed non-delivery or `abandon` to acknowledge an unresolved risk. These choices only release a review hold. None resends a request or restores a document. Session recovery cannot settle an independent child or image job. A busy lock, wrong scope, stale cursor or second resolution fails. Keep the original history. To withdraw an optional service, stop new admissions and remove its grant from the next configuration. Omit the ACP feature to remove the entry point.
