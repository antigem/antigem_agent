# 03 · Providers, endpoints and model controls

[Overview](../README.md) · [Inventory](../research/providers.md) · [Examples](../examples/walkthroughs.md)

## Cover the catalog without shipping hundreds of SDKs

**First route selected in [D03](../DECISIONS.md#accepted-p00-decisions)** — OpenAI-compatible Chat Completions with a user-defined model and endpoint. Start with an isolated scripted peer in P02. Handle ordinary JSON and streaming SSE, including tool-call IDs, fragmented arguments, usage and error replies. The first test path requires no API account. Keep the Responses dialect independent.

Treat a provider as a collection of endpoints. A model has one or more routes. A route selects an operation, wire dialect, auth scheme, capability profile, service limits, price version and compatibility fixes. An account is separate from all of these. The user may have two accounts or two different gateways exposing the same model ID. Never merge them by display name.

The [OpenCode source](https://github.com/anomalyco/opencode/blob/e14884beeebbecff74194ec7bd68c637e8d2bcb7/packages/core/src/models-dev.ts) and [provider docs](https://opencode.ai/docs/providers/) are the behavioral comparison. The dated [coverage ledger](../research/providers.md) counts metadata. The goal is a disposition for every entry and conformance evidence for every advertised feature. A catalog row alone must never become a green compatibility check.

### Catalog flow

1. At release preparation fetch the public feed in a controlled environment. Record origin, digest, input format, timestamp, license and parser version. Separate stable data, experimental v2 and reviewed manual overrides. Preserve canonical ID, ordering and recommended API. Quarantine invalid rows with a reason. Never evaluate SDK names, commands, untrusted expressions or arbitrary environment substitutions.
2. Normalize to a versioned compact index. Bundle a small offline list of provider labels, account requirements, safe template IDs, route summaries and a few common model choices. Store model details and prices in lazily opened provider shards. Measure the index separately from runtime binary size. Offer an optional offline catalog and an explicit refresh.
3. Use signed releases or an equivalent authenticated distribution channel with rollback. Validate size, decompression, schema and origin. Compare endpoint, auth and capability changes. An update cannot redirect a saved secret, silently launch a new plugin or change the selected model. Keep the last good version and pinned custom entries. Cache a failed refresh with backoff. No network calls on every launch.
4. Merge provider-side model discovery only when the user requests it or enables refresh. Page with maximum pages, records, time and bytes. A partial list cannot delete working entries. Separate missing, inaccessible and retired models. Let the user type an exact ID at any time. Avoid probing every provider or endpoint.
5. Resolve the chosen route against model support, credentials, account type, host availability, privacy and requested features. Prefer a user pin, otherwise a compatible reviewed recommendation. Display alternatives with reasons. No automatic cross-account, cross-origin or cross-model retry.

### Implementation order

| Group | First responsibilities | Evidence needed |
| --- | --- | --- |
| Chat Completions | OpenAI-compatible POST, incremental SSE and non-stream forms, indexed tool fragments, finish reasons, structured output, usage chunks, vendor reasoning fields | A minimal local gateway, malformed events, real compatible providers with different tool dialects |
| OpenAI Responses | Typed input/output items, developer content, tool call IDs and outputs, response references, streaming item lifecycle, usage, hosted tool visibility and image events | Stateless and supported stateful modes, partial response, refusal, background status and cancellation |
| Anthropic Messages | System blocks, text, tool use and tool result grouping, images, stop reasons, cache markers, thinking continuity and provider API version | Multiple parallel tools, partial JSON, stop for budget, preserved signed blocks and gateway feature differences |
| Gemini | GenerateContent and streaming, parts, function response IDs/order, safety stops, usage, multimodal media and required signatures. Treat Interactions as a separate dialect. | Function call sequencing, model change, cached input, text with image parts and content blocking |
| Image services | Images generation/edit, image-producing chat routes, native hosted tools and job APIs | Original reference grants, mask handling, cancellation, partial previews, billed failure and recovery |
| Cloud and specialty | Azure deployments, Vertex projects/regions, Bedrock Converse and signed requests, Workers AI, Cohere, account-specific gateways | Approved auth flows, credential refresh, region and project binding, single-operation protocol fixtures |
| Additional operations | Embeddings, reranking where exposed, FIM, OCR, moderation, decisions, speech, transcription, video and live sessions | Dedicated opt-in capability, runtime and media budget. A non-chat model cannot serve as a coding parent by accident. |

For authoritative field semantics pin [OpenAI streaming](https://developers.openai.com/api/docs/guides/streaming-responses), [Anthropic tool use](https://platform.claude.com/docs/en/agents-and-tools/tool-use/overview) and [Gemini function calling](https://ai.google.dev/gemini-api/docs/function-calling) at implementation. Keep provider versions and experimental headers versioned with fixtures. Route-specific capabilities override catalog hints only after explicit validation.

### Beyond the catalog

Audit OpenCode’s [provider plugins](https://github.com/anomalyco/opencode/tree/e14884beeebbecff74194ec7bd68c637e8d2bcb7/packages/core/src/plugin/provider) each release. Include custom OpenAI-compatible, Ollama, LM Studio, vLLM, local inference servers, OpenRouter, LiteLLM, Cloudflare gateways, GitHub Copilot, GitLab, Google AI plans, OpenCode services and supported account-specific sign-ins. Compare account onboarding, headers, model discovery, deployment aliases, service tiers and per-model transformations. Record unsupported commercial or vendor-restricted operations rather than implying an API key works for a subscription. Use documented authentication and authorized application identities. Never borrow CLI tokens or undocumented client secrets. A supported native integration remains a separate choice.

### Advanced request editor

| Layer | What a user may set |
| --- | --- |
| Endpoint | Label, dialect, exact base or absolute operation URL, path template, model/deployment alias, project, tenant, region, API version, method where supported, escaped path/query parameters and discovery route |
| Auth | None, bearer, named API-key header, designated query slot where required, OAuth through an approved client, cloud identity or signing adapter. Profile-specific vault binding. |
| Headers | Add, replace or delete by case-insensitive name. Static text, approved variables and vault references. Custom application labels, vendor versions, feature flags, organization and supported User-Agent overrides. Show generated and transport-managed values separately. |
| Payload | JSON pointer operations to add, replace, merge, append or remove. Typed booleans, numbers, nulls, arrays and nested objects. Provider extras, tool format, response schema, structured output, streaming, storage preferences, stop, sampling, reasoning, service tier and token limits. |
| Conversion | System/developer role mapping, content parts, tool aliases and schema subset, strict mode, known provider compatibility flags, reasoning fields, request envelope and response paths |
| Network | Connect, first-event, idle and total deadlines, proxy profile, CA trust profile, encoding, allowed redirects, pool limits, maximum retries, concurrency, regional policy and maximum response size |
| Accounting | Context window, output reserve, estimator, manual price units, cache rates, image/audio costs, currency, caps, retry budget and uncertainty behavior |

Advanced settings apply to each operation separately. A custom upload route cannot inherit a chat bearer by accident. A provider-level URL change invalidates inherited per-model endpoints unless reviewed individually. Provide an explicit custom JSON/SSE codec with bounded declarative field maps for compatible variations. Proprietary streaming or auth needs a separate reviewed adapter. No user-authored arbitrary code in the HTTP parser.

**Compilation order**. Select endpoint and reviewed dialect → merge profile and model settings → assemble content, continuation and tool definitions → apply explicit wire overlays → run authorized transforms → validate final structure and effects → resolve privacy and destination → freeze sanitized preview and receipt → bind credential and sign at the host → transmit. Repeat validation if a final transform changes authority, body, budget or visibility. Re-evaluate a patch when the model dialect changes. Reject unknown required fields in strict mode. Surface dropped optional fields in compatibility mode. Do not silently strip a requested constraint after an API error.

Allow extensive customization of application fields. Reserve connection framing, generated signatures, content length and destination authority for the transport. Reject newline injection, duplicate authorization schemes, conflicting length fields and untrusted URL user info. Require separate grants for loopback, private LAN and cleartext development endpoints. Block forwarding credentials when following redirects. A raw overlay cannot insert hidden tools, bypass denials, expand a capability or send a second user's files. Apply the same policy to developer previews, probes and hooks.

### Streaming and cost

Use the [shared timeout and retry policy](15-api-recovery.md) from the first codec. Each adapter classifies delivery, retryability, quota state, supported deduplication, receipt lookup and resumability. Transport settings stay outside the model payload. Keep every attempt visible in the inspector.

- A codec consumes ordered bytes and emits typed deltas, accepted items, rate-limit information, usage and exactly one terminal state. Test arbitrary UTF-8 splits, multi-line SSE, keepalives, JSON arrays, NDJSON, compressed streams, truncated frames, repeated IDs, duplicate final usage and HTTP success with an embedded provider error. Apply decompressed size limits.
- Buffer tool arguments by attempt and provider index/call ID. Enforce nesting and size ceilings. Validate full arguments only after authoritative completion. Never execute malformed fragments or repair a destructive call heuristically. Keep provider ordering and continuation references private to the binding.
- Reuse a bounded connection pool per trust and proxy policy. Coalesce credential refreshes per account. Treat timeout after send as uncertain. Retry automatically only when non-application is established or the provider supplies suitable idempotency guarantees. Honor server cooldowns and user limits. Prefer receipt-based resumption.
- Reserve worst-case spend per attempt including output, non-text media, hosted tools and requested hidden jobs. Reconcile input, cached input, cache write, output, reasoning and media according to that provider’s accounting semantics. Do not add already included subtotals. Use fixed-point units and a price revision. Unknown price is never zero. Under a strict cap refuse unbounded requests or ask for a bounded alternative. External runtimes can exceed estimates, so label unsupported hard caps.
- Provider-side storage, prior-response IDs and cache settings are separate controls. A user who requests a stateless session gets an error when the chosen route cannot comply. An API-level opt-out is not evidence of deletion at a third party.

## Provider evidence ladder

Start with the [offline provider matrix](14-offline-testing.md#provider-matrix) for each ID, route and custom endpoint variant. No provider account or installed CLI is required to exercise a codec. Track simulated and live feature results independently.

For each tuple `provider × operation × model × auth × dialect revision × host` track **listed**, **decoded**, **fixture-tested**, **live-confirmed**, **partial**, **blocked** or **unknown** per capability. Record date, sanitized evidence ID, limits and remediation. A live text response does not validate streaming, tools, context size, image edit or auth refresh. Refresh evidence when a route changes. Include failures in coverage counts.

First cover one route per core family with replay data, then representative gateways with explicit owner consent and a spend cap. Expand across the ledger by reusable fixtures and provider-specific exceptions. No burst of hundreds of real requests. Hold advertising of complete compatibility until every targeted feature has dated evidence.

## Implemented Chat Completions subset

[CLI reference](cli.md) · [P02 evidence](../evidence.md#run-002) · [Request reference](https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create/) · [Synthetic streaming capture](../sim/cases/chat.sse)

P02 fixture revision 1 covers one assistant choice, JSON or SSE, indexed function calls, public content and usage. SSE requires a valid finish reason followed by a complete `[DONE]` event. No draft can authorize execution. Use an explicit model and full URL. Provider-specific extras, continuation and live account behavior have separate evidence gates.

## P05 implementation map

Use the [standalone guide](provider-guide.md) for the shipped editor surface. The [route matrix](../sim/cases/dialects.json), [tool continuations](../sim/cases/continuations.json), [per-ID index](../providers/catalog/index.tsv) and [additional compatibility queue](../providers/catalog/plugins.tsv) are separate records. Only the named protocol subsets have simulated exchange evidence. The index remains an inventory. Updates are owner-reviewed local inputs, with no automatic call to a public feed. Existing account and model selections are independent of those updates.
