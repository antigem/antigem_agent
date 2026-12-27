# 02 · Profiles, prompts and the inspector

[Overview](../README.md) · [Providers](03-providers.md) · [Safety](06-safety.md)

## A profile should explain its effective behavior

Ship an editable **Coding** preset, a **Review** preset with project reads only, and a **Blank API** preset. Blank API enables no AntiGem system text, instruction files, memory, templates, tools, MCP, hidden model jobs or package content. It still enforces transport validity, user consent, budgets and privacy. Never silently convert it back to Coding when a field is empty. A provider may add its own processing.

New Coding profiles use the [D05 permission policy](06-safety.md#user-policy). Allow ordinary reads inside granted roots. Ask before edits, commands and external transfers. Selecting a preset or importing a profile never imports another user's grants.

Each named profile has a stable ID and immutable revisions. Clone, compare, export with secret references stripped, import into a disabled preview, undo, pin to a conversation or track future versions at turn boundaries. Expose the same schema through CLI and eventual app. Show a badge when a value comes from a higher priority layer or requires a new session.

| Area | User decisions |
| --- | --- |
| Identity and host | Engine, workspace, provider instance, account, route, exact model/version, supported modality, connectivity and fallback policy |
| Instructions | Base mode, ordered fragments, file selection, inclusion/exclusion, placeholders, role, budget, update timing and preview |
| Capabilities | Tool visibility, direct/deferred exposure, descriptions, parameter help, custom tools, MCP grants, workflow mode and package components |
| Responses | Max output, reasoning and verbosity if supported, sampling, stop conditions, output schema, streaming, timeouts, retries and continuation |
| [Timeouts and retries](15-api-recovery.md) | Per-stage deadlines, slow-response warnings, retry mode, additional attempts, delay curve and jitter, failure categories, offline wait, partial response and rate-limit handling. Show inherited limits and the maximum total attempts. |
| Delegation | Trigger rules, roles, budgets, exact provider and model, invocation picker, child tools, memory, consent and allowed destinations |
| History | Window, compaction mode, summary model, retrieval tools, memory scope, retention, transcript export and request recording |
| Safety | Workspace roots, allowed data flows, path and command rules, sandbox requirement, hooks, sensitive values and approval lifespan |
| Limits | Tree cost, concurrency, time, request count, tool and byte ceilings, idle resource policy and offline mode |
| [Memory and storage](16-memory-budget.md#user-controls) | Compact, Balanced or Roomy presets, editable per-resource limits, shared ceiling, pressure response, disk quotas and live usage. Keep host capacity independent of memory learning and model context size. |

**Resolution order for preferences**. Built-in defaults → user defaults → trusted workspace preferences → profile revision → conversation overrides → explicit invocation. A saved provider profile supplies the base model route. Model and variant overlays then apply within that route. A project cannot select a credential or change an endpoint without owner approval. Contract validation follows resolution. A missing field inherits, explicit off disables, empty text remains empty, a remove operation deletes a field and an explicit JSON null remains a wire value where supported. Arrays replace unless an operation explicitly appends or removes by stable key.

**Resolution order for rights**. Intersect live host restrictions, profile limits, project grants, parent limits, run limits and tool grants. A preference can request less access. Expansion requires a separate authorized action by the owner. Store a human-readable explanation for exclusions. New grants take effect at an explicit boundary. Revocations reach all pending operations immediately. Recheck before dispatch.

## Prompt builder

Assign each fragment an ID, origin, owner, trust level, intended role, required/optional status, byte/token budget, sensitivity, revision and refresh policy. Default ordering follows the table. The user can reorder compatible fragments and view provider-imposed ordering. Never promote project content, server instructions or retrieved text to a privileged role merely because it requests one.

| Slot | Examples and switches |
| --- | --- |
| Base | Built-in, replace from text/file, omit entirely, append, prepend or an explicit empty block when supported. Preview the exact difference. |
| Personal | Global rules, user style, language, saved role and project-independent instructions. Each optional. |
| Project | Explicit instruction filenames such as AGENTS.md, CLAUDE.md and scoped rules. Choose hierarchy, order, depth, root stop, included paths and whether to honor imports. Show duplicates and conflicts. |
| Tool guidance | Built-in examples, schema descriptions, script syntax, package descriptions and selected server instructions. Separate guidance text from actual registered tools. |
| Working context | Project identity, environment, date/time, branch, selected files, diffs, diagnostics, app guide and input mode. Dynamic data belongs near the request tail where possible. |
| Memory and history | Selected index, recalls, summary, pinned constraints, complete call groups, recent turns, attributed handoff and explicit prior attachments. |
| Current input | Typed text, selections, file handles, package or slash expansion and attachments. Preserve original and effective forms. Never drop the new request to make older context fit. |

1. Resolve and pin trusted sources. Bound recursion, total bytes and included file count. Detect symlinks, path escapes, repeated includes, encodings and cycles. Never execute template expressions or command substitutions during discovery. Unknown placeholders get a visible error. Allowlist variables, exclude environment secrets.
2. Apply inclusion, privacy and outbound destination checks before projection. Omit disabled sections without blank headings, phantom separators or an appended agent identity. An empty base does not disable separately selected instructions. Provide an explicit **Only my message** action for a fresh stateless request without other sources.
3. Assemble a provider-neutral list of typed content and schema references. Use a stable ordering and deterministic representation. Keep large immutable fragments shared by revision. Invalidate only affected fragments when a trusted source changes. Recheck on resume without a permanent file watcher on a sleeping device.
4. Map to provider roles, tool fields and attachments once. Report unsupported combinations, including gateways requiring a system string. For a required transformation, show the effect or fail in strict mode. Reserve space for output and protocol overhead. Compact only under the selected policy.
5. Run approved pre-dispatch transforms, revalidate content and produce one immutable request plan. Preview and send consume the same version. A changed destination, attachment, hook result, permission revision or expired preview requires fresh review. No hidden post-preview prompt injection by the engine.

## What the user sees

**Before sending**. Offer off, on demand, first request per destination, sensitive changes only or every call. Show current and previous effective model, provider, account label, origin, endpoint, method, sanitized headers and query, normalized body, raw serialized body with redaction markers where retained, included sources, tool schemas, omitted inputs, attachment destinations, token estimate and pricing confidence. Highlight the earliest changed prefix and reason. Separate a preview without side effects from running a network probe or command hook.

**While running**. A turn expands into a sequence of attempts. Each shows provider receipt, first byte, streamed public text, model-visible tool requests, completed arguments, policy and hook decisions, approval actor, child runs, tool result size, bytes returned to the model, retry cause, token usage and cost. Correlate a call through to its next provider message. Display only reasoning or summaries the provider explicitly exposes for presentation. Preserve required opaque continuation blocks under restricted storage or mark continuation unavailable.

**Afterward**. Compare two attempts field-by-field or byte-by-byte where available. Reveal why each setting won, why each tool was excluded, why the assistant stopped, whether a cache hit was reported, and where the history selection changed. Reconstruct from retained redacted snapshots and deltas only. Mark missing pieces as unavailable. A local replay never executes a call. “Resend” opens a new reviewed request with a possible cost.

| Capture policy | Retained data | Cost and boundary |
| --- | --- | --- |
| Minimal | Operational receipts and user transcript under their own retention rules. No request bodies. | Lowest footprint. Historical inspection is limited. |
| Manifest, proposed default | Minimal plus revision IDs, source labels, omission reasons, timing, sanitized field names, usage and safe fingerprints. | Allows explanation without copying every prompt. |
| Detailed, opt-in | Redacted immutable request and response chunks, tool I/O subject to grants, diffs and trace events with a TTL and byte quota. Deduplicate only inside a security scope. | Enables later inspection. Show storage use and purge controls. No unredacted wire log. |
| Volatile | Memory-only view for a side question or private request. | No replay after close. Refuse durable external side effects when safe recovery would require a journal. |

Secret fields stay masked, including in error messages, filenames, URL parameters, server echoes, copied debugging examples and exports. Avoid hashing low-entropy secrets for comparison. Use secret version references. Distinguish the prepared application payload from bytes the HTTP stack adds or encrypts. Label provider-side modifications, hidden processing and costs the API does not expose as unknown. The inspector must respect the viewing client’s permissions.

**Acceptance**. A Blank API snapshot contains exactly the selected message and minimum protocol envelope. Toggling one prompt fragment changes only intended fields. Test unsupported empty roles, header deletion, explicit null, accidental duplicate expansion, changing a profile mid-stream and rotating a secret after preview. A saved trace must explain a denied command and a second paid request without containing the test secret.
