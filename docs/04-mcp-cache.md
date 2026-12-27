# 04 · MCP changes without unnecessary cache loss

[Overview](../README.md) · [Standalone client](mcp-client.md) · [Tool runtime](05-tools.md) · [Protocol roles](10-protocols.md)

## The hard case

A user is 80,000 tokens into a coding session. They connect a notes server, remove a deploy tool and keep chatting. The next request should discover notes without rebuilding the entire prompt. An earlier model call to deploy might still be streaming. It must fail at authorization even if an old schema is present in a cached conversation.

### What the references establish

| Source | Consequence |
| --- | --- |
| [Claude Code prompt caching](https://code.claude.com/docs/en/prompt-caching) | With deferred tools, the initial list stays stable and later arrivals can be found on demand. With upfront tools, additions and deliberate removal change the prefix. Temporary disconnects can leave definitions unchanged. |
| [Claude Code MCP updates](https://code.claude.com/docs/en/mcp) | Interactive sessions refresh lists after change notifications. A failed refresh may leave old metadata. Stored metadata cannot be proof that a call is currently safe. |
| [OpenAI prefix matching](https://developers.openai.com/api/docs/guides/prompt-caching) and [client-executed search](https://developers.openai.com/api/docs/guides/tools-tool-search) | Ordering, settings and tool definitions can change reuse. A supported search call lets the application supply selected tools later. Provider-side search and client-side search have different disclosure costs. |
| [Anthropic prompt caching](https://platform.claude.com/docs/en/build-with-claude/prompt-caching) | Early tool changes can invalidate later blocks. Supported models can accept certain changes in later messages, including gated inline tool additions. Altering prior blocks can also conflict with preserved thinking. |
| [Gemini caching](https://ai.google.dev/gemini-api/docs/caching) | Route-specific implicit and explicit cache handling differ. Track resource lifetime and cost separately from a history summary or local memoization. |

### Four independent states

1. **Catalog** holds provider and MCP descriptors, origin, server ID, tool ID, description, input/output schema references, version and freshness. Scope by host, project, principal and approved visibility. Avoid putting instructions or raw descriptions from an unknown server in the system prompt.
2. **Connection** records whether a host can currently provide the service, server instance, negotiated revision, transport, auth generation, health and reconnect policy.
3. **Exposure** records which descriptors the model has seen, in which order and under which aliases, per provider session. A reference to a retired tool can survive in old history.
4. **Authority** is the current ability to call a specific operation. Re-evaluate the principal, tool version, resolved arguments, data destinations, approval and host grant before each invocation. An exposure record never confers authority.

## Startup, search and discovery

Let users configure two independent axes per server. Connection may be **eager**, **on first use** or **disabled**. Model exposure may be **always listed**, **provider-deferred**, **local search** or **hidden**. Offer presets for frequent, occasional and disabled use. A disabled server has no live execution path. A newly added lazy stdio server without metadata can be found by its user-supplied label. Explain that first discovery runs an executable and require the relevant trust decision before connecting.

- Prefer the [negotiated MCP version rules](https://modelcontextprotocol.io/specification/2026-07-28/basic/versioning). Support a modern per-request version path and separate legacy initialization path. Handle stdio and streamable HTTP including auth, reconnect, event stream and cancellation per revision. Probe only approved servers. Do not infer a version downgrade from arbitrary network or authentication failure. Test actual transport-specific fallback rules. Add older HTTP/SSE only when compatibility needs justify it.
- Acquire paginated [tool lists](https://modelcontextprotocol.io/specification/2026-07-28/server/tools), resources and prompts with separate capability flags. Limit pages, descriptors, schema depth, recursive references, description bytes and refresh time. Load substantial resources on request. Preserve structured content, text, images and tool-level errors. Parse known text-encoded results with an explicit adapter.
- Cache a validated revision per authorization scope. Coalesce notifications, serialize refreshes for a server, publish an atomic diff after a complete result and disregard obsolete responses. A change invalidates affected call certificates until the new revision is known. Mark stale results on failure and surface a retry. Revalidate before reuse.
- Pool only compatible, explicitly shareable connections with the same executable or origin, principal, environment, working scope, authorization, protocol and isolation semantics. Stateful servers default to private connections. A client whose server can call back for files, sampling, roots or elicitation needs an explicit routing and grant policy. Disable unimplemented callbacks. Release idle processes according to a user cap. No background busy loop.

## Decide how tools reach the model

For each session, pin an initial tool representation, stable instruction block and provider settings. Preserve canonical field order and byte representation of prior items where the API requires it. Keep dynamic values such as current time, active branch, tool counts, revisions, workspace diffs and model availability out of early descriptions. Track the earliest affected segment. Never reorder previous tool results to optimize a cache.

| Path | Choice | Tradeoff |
| --- | --- | --- |
| Frequent built-ins | A small direct set chosen once for the session | Low discovery latency. Editing those schemas may cost a new prefix. |
| Native client search | Provider-supported deferred discovery with client-selected results | Best when a model handles tool references reliably. Confirm whether schemas are actually withheld. |
| Portable search | Fixed `search_tools`, `describe_tools` and `call_tool` functions, optionally `execute_workflow` | Works with ordinary function calling. The model may need another round trip. The generic caller still validates against the full local schema. |
| Native updates | Capability-gated append/update operations for that route | Check exact allowed change, headers and continuation state. Add-only support cannot imply removal. |
| Eager-only | Explicit schemas for the new request, with prefix impact preview | Needed for models that fail at search. Prefer correctness to retaining a prefix. |
| No tool support | Text-only, no covert parsing of generated commands | Offer a different route when the task needs tools. |

Index metadata lazily. Start with bounded lexical ranking, exact IDs, aliases and descriptions. Use user pins and local recent selections only inside the same scope. Return a small page, the required argument shape and an opaque versioned handle. Never disclose hidden names in counts or search results. Return the resolved tool identity and effect class in the UI. A tool alias must never be reassigned to a different server mid-session. Avoid recursive search of search tools.

### Live changes

| Change | Immediate local action | Next model boundary |
| --- | --- | --- |
| Server added while streaming | Save configuration, establish trust, discover if allowed. The already sent request remains immutable. | Search sees the new tool. Optionally append one terse authorized update about new functionality near the tail. No full server manifest in the system message. |
| Server temporarily offline | Mark unavailable. Keep its identity and deny new dispatch until revalidated. | Preserve prior exposure if policy permits. Explain unavailable when requested. No fictitious success. |
| Schema or effect changes | Retire old handles, invalidate proposals, prompts and approvals tied to them. Recompute risk. | Rediscover using a fresh handle. Never run old arguments against new behavior. |
| Tool intentionally disabled | Revoke first, invalidate children and pending decisions, cancel eligible work. Record ambiguous in-flight effects. | Remove active exposure, use a supported removal update or rebuild as required. Generic search schema can remain. |
| User requests removal of sensitive metadata | Stop outgoing requests containing old data, invalidate dependent caches, summaries and inherited snapshots. | Build a fresh sanitized session if prior references cannot be removed. Disclose what already left the device. |
| Role, provider, credential or account changes | Recompute origin, destination, capability and state compatibility. Retire or isolate connection and cache handles. | Offer a new binding and reviewed context transfer. No cross-principal cache reuse assumption. |
| User edits early instructions | Show affected prefix and whether a new provider chain is necessary. | Apply immediately at a safe boundary, defer cosmetic edits until compaction, or start a new branch as chosen. |

**Worked sequence**. At revision 40 the request contains four fixed built-ins and three search functions. The user connects Notes and revokes Deploy during generation. Revision 41 removes Deploy rights before closing its socket. A streamed `call_tool` for Deploy completes after that change and receives `tool_revoked`. The next model step calls `search_tools` and receives a Notes handle scoped to this run. The typed dispatcher resolves and validates the Notes operation. On the portable path the initial seven definitions stay byte-identical. Only the chosen results and any approved delta extend history. If Deploy was an eager direct definition, the exposure must also change. An in-flight external deploy already accepted by a server remains an uncertain effect until reconciled.

## Cache observability

Capture the projected request's longest unchanged prefix by segment and a reason for the first difference. Label this an estimate. Track provider-reported cache read, creation, ordinary input, time to first byte and price independently. On supporting providers place cache markers at reusable boundaries within their limits. A dynamic delta sent as a tool result must correspond to a real call. Use a supported context item or wait until the next real user turn. Never fabricate an assistant or user decision.

Compare no change, event burst, disconnect, add, intentional disable, policy revocation, account rotation, edits, resume and compaction on identical histories. Test an old call arriving after revocation and an old response racing a newer refresh. Check both request bytes and reported usage. Even an identical prefix can miss because of expiry, minimum length, routing and provider policy. Include extra search turns and context cost in the comparison.
