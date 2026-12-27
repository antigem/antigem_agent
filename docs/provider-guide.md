# Standalone provider guide

The [P05 simulator](../sim/cases/p05.json) uses reviewed synthetic requests and ephemeral HTTP peers. A passing route identifies a local implementation and a test surface. Live access, model availability, accepted parameters, prices, account terms and quality are unconfirmed for every provider.

## Start offline

Use the [CLI setup](cli.md). The sample gateway uses a reserved domain and a synthetic deployment. The following operations only read local data.

```sh
antigem catalog search google
antigem catalog info openai
antigem catalog models anthropic
antigem catalog profile openai gpt-4.1-mini responses > example-profile.json
antigem capabilities examples/gateway.json
printf 'Review the selected change.' | antigem preview examples/gateway.json
antigem recovery examples/gateway.json slow_reasoning > slow.json
antigem compare examples/gateway.json slow.json
cargo sim case dialect-matrix
cargo sim case route-http
```

Use `antigem profile blank URL MODEL` with an exact operation URL and any model ID. Use `coding` or `review` to expose granted project tools in `code`. For a catalog example, select an exact listed model and dialect. Change the model, route and limits in your own profile. No automatic model discovery, credential lookup or endpoint probing runs at startup. The built-in examples supply conservative local context settings, with no verified model window or price claim.

## Edit a profile

`antigem set FILE POINTER JSON` replaces one existing field. `antigem edit FILE` reads a JSON array of edits on stdin. Both write the new revision to stdout. Use a separate output file. `profile-export FILE` removes header maps and the credential handle and disables dispatch. `profile-copy FILE NEW_ID` also assigns a new profile ID. `profile-restore FILE OLDER` restores a prior revision of the same profile as a disabled new revision. Inspect all other content before sharing. Rebind credentials and set `/route/preview_only` to false through a reviewed edit before dispatch. The JSON value of `route.overlays` is another array of edits applied to the outgoing provider body. Each operation uses JSON Pointer escaping. Add requires a missing object member or valid insertion position. Replace and remove require an existing target. Append requires an array. Merge recursively merges objects. Arrays replace on merge. An explicit null remains a JSON value when the field supports it.

```sh
printf '%s' '[{"op":"replace","path":"/route/developer_role","value":false},{"op":"append","path":"/route/overlays","value":{"op":"add","path":"/temperature","value":0.3}}]' | antigem edit examples/gateway.json > edited.json
printf '%s' 'Inspect this request.' | antigem preview edited.json '{"layer":"invocation","settings":{"first_event_timeout_ms":150000}}'
```

- **Route.** See the [sample](../examples/gateway.json) and [schema](../providers/src/editor.rs). Use `{model}`, `{deployment}`, `{tenant}`, `{region}` and `{project}` only in the path. Use the query map for non-secret parameters. Names and values are URL-escaped. Google streaming needs the matching stream operation and typically `alt=sse`. Verify the projected URL in the preview.
- **Headers.** The top-level map supplies static headers. The route map replaces them case-insensitively or deletes with null. The client reserves framing, authority, credential and signature headers. Unknown fields are rejected. Never put credentials in this map. A reviewable protocol extension can use an explicitly listed `x_` field or `vendor_options` in `compatibility_fields`. Only permit audited data fields. Overlays cannot replace tools, messages, model, authority, prior response references, credentials or generated envelope fields.
- **Auth.** A null credential selects unauthenticated access. Otherwise use a scoped host handle. The CLI prompts with echo disabled. The supported auth kinds are `bearer`, `header` with a name, `query` with a name, `oauth` for an already authorized access token and `aws` with a region. A change of authority or account requires a fresh binding. Prefer a header when possible. Query credentials may appear in upstream logs. There is no browser sign-in, CLI token borrowing or subscription fallback.
- **Bedrock.** Supply `https://bedrock-runtime.REGION.amazonaws.com/model/{model}/converse`, choose the `converse` dialect, disable streaming, set the region in auth and enter `ACCESS_ID:SECRET` or `ACCESS_ID:SECRET:SESSION_TOKEN` only at the hidden prompt. The native signer uses the immutable payload and refuses other signing origins. It never consults instance metadata.
- **Visibility.** The optional alias map renames a registered tool on the wire. It cannot grant another tool. `developer_role` selects the developer role for compatible dialects. `stateless` forces storage off on the two OpenAI formats. Provider-side retention outside the request remains unknown. Signed tool-call context is held in memory under the original profile, account, credential version, endpoint and model. Previews mask the protected fields. If this context is lost across a restart the CLI declines to fabricate it.
- **Network.** Enable `gzip` for bounded gzip replies. Compressed and decoded byte limits both apply. `keep_alive_ms` controls the single idle connection, with zero disabling reuse. Redirects and implicit proxies stay disabled. HTTPS uses the bundled trust roots. Numeric loopback can use HTTP. Set `private_network` deliberately to allow a hostname resolving to a private address. Link-local destinations remain blocked.
- **Recovery.** The presets are `interactive`, `no_retries` and `slow_reasoning`. Settings under `recovery` form the base. Matching `recovery_rules` apply from user through workspace, profile and conversation, then the one-request invocation argument to `preview` or `chat`. Within a layer, provider, account, model and operation increase specificity. Later tied rules win. Inspect limits and sources in the manifest. Every stage uses milliseconds. Retry policy stays outside the provider JSON. No custom route assumes non-acceptance after a failed upload.
- **Price.** Use a versioned price object with a three-letter currency code. Input, output, cached and cache-write rates are millionths of that currency per million tokens. Cached and reasoning units are subtotals. Estimates round up to a millionth. `cap_micros` checks a conservative per-operation reservation including retry allowance and output bound. It rejects unknown prices and unsupported bounds. It cannot impose a billing limit on an external service.

## Protocol evidence

The fixtures in [dialects.json](../sim/cases/dialects.json) and [continuations.json](../sim/cases/continuations.json) pin local revision 1 of these subsets. Each route has success, error, truncation and cancellation coverage. The extra protocols are separate from the 338 metadata rows.

| Profile dialect | Supported surface | Limits and reference |
| --- | --- | --- |
| `chat_completions` | One JSON choice or SSE, indexed calls, usage and aliases | Requires finish and complete stream marker. [Chat reference](https://developers.openai.com/api/reference/resources/chat/subresources/completions/methods/create/) |
| `responses` | Typed input, item and argument events, completed output, prior call results and opaque reasoning continuation | Completion must cover the full response. Hosted tools, background execution and automatic response lookup are disabled. [Streaming](https://developers.openai.com/api/docs/guides/streaming-responses) and [function calling](https://developers.openai.com/api/docs/guides/function-calling) |
| `messages` | Version 2023-06-01, system blocks, parallel calls, tool results, thinking signatures and cache usage | Rejects incomplete blocks and server-side tools. [Streaming reference](https://platform.claude.com/docs/en/build-with-claude/streaming) |
| `gemini` | GenerateContent and streaming, function response groups, signatures, usage and safety stops | Partial function argument variants are rejected. Interactions is separate. [API](https://ai.google.dev/api/generate-content) and [tool calls](https://ai.google.dev/gemini-api/docs/function-calling) |
| `converse` | JSON text, tools, tool results, usage and regional signing | No event-stream adapter. [Converse](https://docs.aws.amazon.com/bedrock/latest/APIReference/API_runtime_Converse.html) and [signing](https://docs.aws.amazon.com/IAM/latest/UserGuide/reference_sigv-create-signed-request.html) |
| `custom` | Map model/messages keys and response text, done and optional usage pointers. JSON, SSE, NDJSON or bounded JSON array | Text only. Select `framing` as `sse`, `ndjson` or `json_array` for streams. No embedded code. |
| `embeddings` | Single-input JSON, bounded numeric vector and usage | Use operation `embed`, blank mode and streaming off. Unavailable as a coding parent. |

## Catalog changes and traces

Use `catalog plugins` for the independent gateway list and `catalog license` for attribution. [The pinned index](../providers/catalog/README.md) preserves the original identifiers. A manual model is independent of index updates.

Prepare a local JSON snapshot with `schema: 1`, a monotonic integer `revision`, a source ID, license and an array of [provider shards](../providers/catalog/anthropic.json). Use `catalog inspect PRIVATE FILE` to compare the current revision. Match the digest against an independently authenticated source. With that trusted digest, `catalog install PRIVATE FILE SHA256 OLD_REVISION` activates the snapshot transactionally. Use zero for the first revision. `catalog models PRIVATE SOURCE ID` opens a single installed shard. `catalog rollback PRIVATE SOURCE CURRENT_REVISION` restores the previous pointer. No catalog change updates existing profiles or credentials. There is no automatic online refresh.

`compare FIRST SECOND` reports the first differing byte and changed top-level fields in two locally supplied JSON objects. It omits values. Durable coding traces are opt-in and off by default. Use `resources PRIVATE set /resources/disk/trace_mib 4` for a 4 MiB local quota. The `trace_ttl_s` setting controls expiry. `sessions PRIVATE traces ID 0` pages sanitized requests and decoded public response records. Oversized bodies can be omitted. `sessions PRIVATE purge-traces ID` deletes those records. They stay separate from normal exports and forks. Prompts and model text may still contain unrecognized private data, so keep the state directory private.

## Discovery and prefix settings

The [MCP client](mcp-client.md#prefix-inspection) uses an explicit `/route/client_search` flag for [client-executed Responses search](https://developers.openai.com/api/docs/guides/tools-tool-search). Models and gateways vary. Only enable it when supported by the selected destination. The `/route/cache_system` setting places an [explicit Messages breakpoint](https://platform.claude.com/docs/en/build-with-claude/prompt-caching) at the end of an existing system block. Both default to false. The generic request editor can set them. Keep the first changed byte estimate separate from [reported cache usage](https://developers.openai.com/api/docs/guides/prompt-caching).
