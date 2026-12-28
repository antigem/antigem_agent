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
