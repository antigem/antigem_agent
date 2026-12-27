# Standalone MCP client

[CLI](cli.md) · [Discovery design](04-mcp-cache.md) · [Permissions](policy-guide.md) · [Offline evidence](../evidence.md#run-009)

Use the Linux coding CLI with a durable private directory. The `mcp` feature includes the Rust client and its transports. Omit it from a custom build to exclude the adapter. The CLI opens no MCP connection unless you supply a configuration file and grant trust.

```sh
antigem code PROFILE ROOT PRIVATE --mcp SERVERS
antigem resume PRIVATE ID PROFILE ROOT POLICY --mcp SERVERS
```

Start with a private copy of [the disabled example](../examples/mcp.json). Use an owner-only regular file, mode 0600, outside the project. Set the exact endpoint, choose the operations and effects you have reviewed, then choose the connection and exposure modes. A server may describe an operation as safe. Only the host grant and the current policy determine permission. A remote service can make changes or incur charges.

## Connection and visibility

| Setting | Choices |
| --- | --- |
| `connect` | `disabled` has no execution path. `eager` connects on approval. `lazy` keeps the label until you request a connection or approve a search for that exact label. |
| `exposure` | `hidden` omits the service from discovery and dispatch. `portable` uses three fixed local functions. `eager` lists direct functions. `native` requires an explicitly enabled Responses client search route. |
| `protocol` | `auto` probes discovery, `modern` requires 2026-07-28 and `legacy` requires 2025-11-25. |
| `notifications` | Enable eligible list-change subscriptions. Without subscriptions use manual refresh to check for remote changes. |
| `grants` | Name tools, resource URIs and prompts separately. An empty set authorizes no entries. A tool rule can pin ranking, assign a stable `mcp_` alias, declare `read`, `write` or `opaque`, require exact argument values and allow specific parameter headers. |

Inspect the service and destination before entering `trust`. Each model operation also requires its own approval. A generic `call_tool` must pass both the generic operation policy and the resolved alias policy. An `origin` of `mcp` lets policy select this path. A model request containing a result goes through normal outbound review. If authority changes while a tool is streaming or waiting for approval, an old call cannot dispatch.

| Trusted terminal command | Effect |
| --- | --- |
| `/mcp` | Inspect health, negotiated era and owner-visible descriptor counts. |
| `/mcp-connect ID` | Start an approved lazy connection or explicitly reconnect. |
| `/mcp-refresh ID` | Request a fresh, atomic inventory. A failed refresh leaves old metadata unavailable. |
| `/mcp-disconnect ID` | Close the transport and invalidate its handles. The connection grant can be used for an explicit reconnect. |
| `/mcp-disable ID` | Revoke before teardown. Clear the catalog and saved connection permission for this invocation. |
| `/mcp-forget ID` | Revoke, invalidate automatic history and summaries and stop the active turn. Separate transcripts, traces and data already sent may still exist. |

The configuration file remains the owner's source for a later launch. Change `connect` to `disabled` there for a lasting opt-out. A new launch needs fresh review. Closed or revoked transports do not imply that previously sent work was cancelled remotely. Check an uncertain effect at the destination before using [session recovery](cli.md#save-and-reopen-a-session). Resumption cannot replay volatile service handles.

## Transports and authorization

**Streamable HTTP** uses HTTPS or numeric loopback HTTP. The same native address checks apply to a service as to a provider. Set `private_network` only for an approved private destination. Redirects, ambient proxies, cross-origin credential forwarding and unsolicited callbacks are unavailable. Connections are private to a binding. Enter a bearer in the hidden terminal prompt if `bearer` is true. Use a credential specifically issued for this MCP resource.

For a pre-registered OAuth public client, replace the HTTP endpoint with a configuration like this. Do not supply a bearer alongside OAuth.

```json
{
  "kind": "http",
  "url": "https://notes.example.invalid/mcp",
  "oauth": {
    "issuer": "https://identity.example.invalid",
    "client_id": "your-registered-client",
    "scopes": ["notes:read"],
    "callback_port": 0
  }
}
```

The approved flow uses an unauthenticated challenge, protected-resource metadata and authorization-server or OpenID metadata. The protected document must stay on the resource origin. Issuer metadata and endpoints must match the configured issuer and origin. Scope escalation requires a new grant. The CLI displays a URL to open on the execution host. Allow a loopback callback at `http://127.0.0.1:PORT/callback` in the client registration. Use a fixed port if required by the registration. The client uses S256 PKCE, state, response issuer validation and a resource indicator for both authorization and token exchange. A callback expires after three minutes. No dynamic registration, embedded login, silent refresh or persistent token storage is enabled. Reconnect explicitly after expiry. See [modern authorization](https://modelcontextprotocol.io/specification/2026-07-28/basic/authorization) and [legacy authorization](https://modelcontextprotocol.io/specification/2025-11-25/basic/authorization).

**Linux stdio** requires an explicitly trusted, digest-pinned ELF program. It runs with the account's file and network privileges. Its own actions can exceed the agent's mediated file permissions. Use only a reviewed service and a dedicated working directory. Compute its SHA-256 with `antigem policy digest /absolute/file` in a jobs-enabled build. Set `kind` to `stdio`, `trusted_process` to true and specify `executable`, `sha256`, `directory`, an `arguments` array and an `environment` object. Use `credential_env` for one optional hidden value. The process receives a cleared environment with explicit additions, newline-delimited JSON and no shell interpolation. A missing digest match, symlink, inappropriate file permissions or unsafe loader setting blocks startup. Closing the service terminates its process group. A process that deliberately escapes its group is outside this trust boundary.

## Protocol subset and limits

The pinned [modern versioning rules](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning), [stdio binding](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/stdio), [HTTP binding](https://modelcontextprotocol.io/specification/2026-07-28/basic/transports/streamable-http) and [legacy transports](https://modelcontextprotocol.io/specification/2025-11-25/basic/transports) drive distinct wire paths. The implementation probes `server/discover` before legacy initialization in auto mode. An unrecognized stdio error or a silent stdio probe can select initialization. HTTP fallback uses an unrecognized 400 probe response. Recognized modern errors, HTTP authentication failures, arbitrary network failures and redirects do not switch protocols.

Modern HTTP requests mirror method, applicable name or URI and granted `x-mcp-header` fields. Review the mirrored values as well as the body. Headers can be logged by intermediaries. Unsafe values use the protocol's encoded representation. Do not mirror secrets. A changing list suspends dispatch immediately. The client checks subscription IDs, debounces notifications, processes bounded pages and replaces an inventory only when the entire refresh succeeds. A modern stream must acknowledge the requested notifications. The legacy path supports initialization, session ID reuse, a GET listener and one continuation from the last event ID. There is no deprecated HTTP+SSE fallback.

- The example shows independently adjustable ceilings. The host-wide discovery budget, the v1 envelope and engine result limits still apply. One operation runs at a time per service. List changes can cancel an in-flight operation. Idle monitors park on a change or deadline.
- The bounded schema subset covers object properties, local definitions, arrays, required fields, enum and constant values, numeric and length limits, limited patterns and composition. Unknown validation keywords, cycles, excessive depth and external references exclude the affected tool. Duplicate identities and broken pagination invalidate the refresh. Use `adapter: "text_json"` only for an intentionally JSON-encoded text reply.
- The client preserves structured results, text, tool errors and bounded content blocks. Top-level tool images can become normalized private artifacts in a media-enabled build. The model receives artifact references. Resource links never cause an automatic fetch. Prompt text remains untrusted. Sampling, roots, elicitation, arbitrary server callbacks and automatic multi-round input are unsupported.

## Prefix inspection

Portable exposure uses `search_tools`, `describe_tools` and `call_tool`. A search page supplies handles and required fields. Large lists do not enter the original model request. Direct exposure uses one schema per granted item. For [Responses client-executed search](https://developers.openai.com/api/docs/guides/tools-tool-search), set the profile's `/route/client_search` to true and select `native` only when the target supports it. The client answers a real search call with the matching call ID and the selected tool definitions. Server-executed search is not enabled. For an eligible Messages profile, `/route/cache_system` marks the end of the existing system block as ephemeral.

The inspector compares actual application bytes, reports the first changed segment, flags incompatible bindings and shows reported cache units separately. It does not persist an extra prompt archive. Matching bytes do not guarantee a cache hit. The offline counters are synthetic. See [the cache design](04-mcp-cache.md) and [test instructions](14-offline-testing.md).

## Embedding boundary

The [protocol types](../mcp/src/protocol.rs) and [catalog](../mcp/src/catalog.rs) are usable independently of the Linux CLI. A host supplies a `Peer` for an approved service, a unique session nonce and an authorization generation. Bind every peer to the authenticated actor, owner generation, project and connection grant. A trusted host must recheck `Packet::before_send` immediately before upload and must report an ambiguous send as uncertain. Deliver change notifications to the registered listener. Drop a monitor to stop its maintenance task and explicitly disable a service to revoke it.

Keep the approved `Surface` for the life of the originating provider request. A new catalog snapshot does not update that object. Resolve the full operation through `Hub::review`, apply policy to its final alias and arguments, display the exact intent and require confirmation. Only the trusted controller supplies an approval. The CLI uses both the session permit and the one-use MCP intent. Recheck the selected surface before transferring a provider request with direct or loaded definitions. Commit result and effect state at the session boundary. The built-in host does not export any service permission to another host or agent.

Transport implementations and tests follow the pinned [2026-07-28 schema](https://modelcontextprotocol.io/specification/2026-07-28/schema), [subscription filter](https://modelcontextprotocol.io/specification/2026-07-28/basic/patterns/subscriptions) and [2025-11-25 initialization flow](https://modelcontextprotocol.io/specification/2025-11-25/basic/lifecycle). See the [probe fixtures](../mcp/tests/probe.rs), [grant and refresh fixtures](../mcp/tests/catalog.rs) and [transport peers](../sim/src/p09/mod.rs) for the exact supported subset.
