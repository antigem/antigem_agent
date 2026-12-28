# ACP v1 ledger · AntiGem as client

[Agent ledger](acp-agent-v1.md) · [Role design](10-protocols.md)

The client role uses protocol 1 and the same schema 1.26.1 baseline as the agent role. P13 establishes editor obligations through a scripted peer and an independent SDK 5.10.0 client. Production outbound sessions have their own evidence.

| Client responsibility | P13 peer behavior |
| --- | --- |
| Launch and lifecycle | The SDK harness launches the built Linux executable over stdio with a temporary root, private settings and local server. Scripted peers use fragmented in-process streams, optional capabilities and explicit EOF. |
| Initialize and authenticate | Negotiate before setup. Authenticate with the advertised method. Inspect state and logout. Never put a bearer in a frame. |
| Sessions | Send exact absolute cwd and selected MCP declarations. Track IDs, listing cursor and accepted title. Separate resume, load replay, close, fork and delete. |
| Prompt and cancellation | Distinguish ordered updates from the final response. Keep independent response and callback IDs. Cancel by session or request, handle late decisions and close uncertain effects for review. |
| Model controls | Use advertised option IDs, accept the returned selection, respect defaults and changed reasoning options. |
| Tool requests | Answer only a pending permission by option ID or cancel. An elicitation answer is separate. The scripted editor simulates one project buffer and a terminal with explicit kill and release. |
| Optional services | Advertise only implemented filesystem, terminal, elicitation and metadata capabilities. Omitted or wrong versions confer no authority. |
| Unsupported behavior | No tunneling, quota or provider administration, supplied bearer tokens, arbitrary launch or v2. Live vendor compatibility remains unconfirmed. |

## P15 production Rust client

[Picker and child setup](acp-client.md) · [Linux fixtures](14-offline-testing.md#p15-outbound-acp) · [Review of version 2](acp-agent-v1.md#version-boundary)

Protocol version 1 with the 1.26.1 schema baseline and the 5.10.0 SDK in the separate test workspace. The production client uses the same bounded Rust framing as the agent. Optional features are independently gated. These rows describe the standalone client, independent of the agent's own advertised capabilities.

| v1 obligation | Client implementation | Evidence and boundaries |
| --- | --- | --- |
| Transport and `initialize` | One isolated process per connection. Pin executable and directory, clear environment, suppress stderr, observe PID and sockets, close the owned process group. Verify protocol number before setup. | picker-discovery, picker-isolation, picker-loss. No v2 fallback. |
| `authenticate`, `auth/status`, `auth/status_update`, `logout` | Validate the configured method against the peer. Honor advertised status and logout. Do not relay terminal authentication or pass a provider credential. | picker-adapter. Actual sign-in, foreign vaults and account ownership unconfirmed. |
| `session/new`, `session/list`, `session/options` | Bind the exact working directory. Filter listing pages by it. Distinguish advertised capabilities, authorized declarations and those accepted at successful session setup. | picker-adapter, picker-loss. A mounted declaration does not prove that the peer connected to an MCP server. |
| `session/load`, `session/resume` | Explicit choices checked independently. Require identical saved profile, account, host, workspace and launch fingerprint. Keep replay out of the local journal. | picker-adapter, picker-isolation, picker_terminal.py. No silent replacement if unavailable. |
| `session/set_title`, `session/close`, `session/delete` | Each requires its advertised capability and current native session. Local history is independent. | picker-adapter. Archive, fork, status, cursor and extra-directory extensions are unavailable. |
| `session/set_config_option`, `session/set_mode` | Accept grouped and flat select choices and Boolean options. Validate returned selection. Honor pinned model and legacy modes. Refresh options, commands and mode updates. | picker-adapter and picker_terminal.py. No vendor-specific controls. |
| `session/prompt`, `session/update` | Text and resource links. The library gates image, audio and embedded textual inputs on capabilities. Stream bounded progress, public lines, plans, usage and tool updates to the observer. Screen the final public text. Keep private thought content out of the journal. | picker-adapter, picker-isolation. CLI sends text only. The local journal stores the caller and final text, not an independent copy of binary blocks or every event. |
| `session/request_permission`, `session/cancel`, `$/cancel_request` | Only a live prompt on the exact session may receive a one-shot option. No persistent grant. Reject repeated call IDs during the turn. Cancel pending decisions, drain the terminal response with a deadline, reject unconfirmed delivery. | picker-cancel, picker-child. A reply boundary fences subsequent text even if two lines arrive in one read. |
| `fs/read_text_file`, `elicitation/create` | Optional explicit allowlist, descriptor-relative reads, line limits, 16 KiB excerpt and separate review. Optional single string form with a 4096-byte ceiling. | picker-services. No URL mode, elicitation completion, client writes, terminal service, hidden credential or app callback. Unsupported methods receive -32601. |
| MCP and extensions | Selected stdio or negotiated HTTP only. No inherited secrets, OAuth handoff, tunneled MCP, SSE declaration, provider management, quota operations, subagent capabilities or private extensions. | picker-adapter, picker-loss. External processes can act independently. |
| Delegated operation | P12 exact target, scoped owner approval for launch and transfer, optional metered permission choices and bounded report. One child binding, no recursive lineage and no hidden fallback. | picker-child and picker_terminal.py. No parent model requirement. External charges stay unknown. |
