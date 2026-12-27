# 05 · Built-in tools, images and workflows

[Overview](../README.md) · [Permissions](06-safety.md) · [MCP](04-mcp-cache.md)

## Tool contract

Each registration has a namespaced stable ID, revision, source, display name, model alias, description, input and output schemas, supported hosts, resources, effect class, sensitivity, network destinations, cost hint, cancellation method and output limits. The effective policy can be stricter than a tool’s declaration. Treat unknown effects as potentially destructive and billable. Do not trust a server-provided read-only annotation alone.

Offer enable/disable, visibility mode, user description, examples, alias, per-operation argument restrictions, permission, result size, concurrency and profile scope. Editing prose cannot alter the actual implementation contract. Custom tools may use an approved command with typed arguments, a bounded HTTPS template, an MCP mapping, a reviewed workflow or a host callback. Provide schema preview and a dry run with fake inputs. No raw command concatenation or implicit access to process environment.

### Built-in backlog

| Family | Proposed operations | Behavior and limits |
| --- | --- | --- |
| Workspace | `list_files`, `glob`, `search`, `read_file`, `read_range`, `stat` | Native directory traversal and streaming reads, ignore rules, encoding hints, binary detection, line offsets, paging, context lines and maximum matches. Never open secret paths just to rank them. |
| Editing | `apply_patch`, `replace_text`, `create_file`, `move`, `trash` | Read revision, show unified diff and affected paths, reject ambiguous replacement, preserve line endings and permissions. Detect external edits, avoid clobbering unsaved editor buffers. Recoverable trash when available. |
| Source control | `status`, `diff`, `log`, `blame`, `checkpoint` and explicit mutating actions | Prefer a host service. Track user edits separately. Guard checkout, history changes, commit, push and deletion. Respect independent repository roots and worktrees. |
| Execution | `run_process`, `shell`, `job_status`, `read_output`, `send_input`, `stop_job` | Argument-vector execution first, optional shell and PTY. Explicit working directory, environment, deadlines and process-tree control. Private bounded output spools. |
| Code intelligence | `symbols`, `references`, `diagnostics`, `definition`, `format` | Reuse an authorized language service. Never launch a server for a simple read. Formatting is a write. Mark data stale when document versions differ. |
| Knowledge | `web_search`, `fetch`, `read_resource`, `read_history`, `memory_recall`, `memory_propose` | Explicit services and destinations. Limit redirects, bytes, decompression, retention and cross-provider disclosure. Return cited sources and untrusted text. |
| Images | `view_image`, `generate_image`, `edit_image`, `save_artifact` | Independent grants for reading, disclosure, billable generation and saving. Support image parts from MCP and providers. |
| Interaction | `ask_user`, `update_plan`, `task_list`, `select_files` | Structured choices with a typed alternative. Approval and user input are different events. Keep task progress inspectable. |
| Coordination | `spawn_agent`, `send_agent_message`, `get_status`, `wait_agents`, `get_result`, `cancel_agent` | Scoped run handles. Share the [coordinator](08-agents.md). Suspend waits without polling a model. |
| Extensions | `search_tools`, `describe_tools`, `call_tool`, `load_skill`, `execute_workflow` | Search only visible entries. Versioned handles. Workflow calls re-enter normal authorization. |
| Host integrations | Notes, browser, terminal, phone control, Jarvis and other existing handlers | Advertise only when the owning host provides them and the session has the grant. Keep separate from the portable core. |

Start with read, search, patch and user questions. Implement other families behind visible milestones. A user disabling an operation must remove every alternate route the engine controls, including scripts and indirect aliases. If a shell could reproduce a disabled operation, require independent containment or disable the shell under strict policy.

## Common execution sequence

1. Assemble a complete call and reject invalid framing, excessive arguments and unknown IDs. Bind the requester, trusted root, tool and expected revision. Run preflight and eligible hooks. Validate again after any change.
2. Compute effective risk and resources. Show final arguments, source, diff, destination, requested spend and conflicts. Obtain required consent for that exact operation. Recheck freshness and acquire resource leases.
3. Journal intent. Execute with a deadline, bounded memory and cancellation. Stream progress and record whether an effect is confirmed. Avoid retrying ambiguous writes. Save the artifact or result before handing it to another operation.
4. Normalize to success, blocked, invalid, unavailable, failed, cancelled or uncertain. Return an appropriate error result for the original provider call. Include a useful correction, truncated output flags, cited references and a path to more detail. Inspect untrusted output before any destination.
5. For multiple calls, execute independent reads concurrently and serialize overlapping effects. Parallelism is a limit, never a promise. Record a result for each accepted call including skipped work. Preserve protocol group ordering.

## Image operations

See the [standalone implementation guide](media.md) for implemented operations and limitations.

The chat model and image model can be different providers. Give images a dedicated profile with exact model, preferred route, supported operations, size/aspect options, quality, format, count, transparency, safety settings where exposed, edit strength or seed where supported, spend ceiling and output location. Do not invent unsupported controls. Cover both [hosted OpenAI generation](https://developers.openai.com/api/docs/guides/tools-image-generation) and [Gemini image generation and editing](https://ai.google.dev/gemini-api/docs/image-generation) through capability-specific projections.

| Path | Operation | Approval boundary |
| --- | --- | --- |
| Input | User attaches an image, or `view_image` reads an allowed file, identifies media type and dimensions and supplies a bounded derivative. | Local read and external vision disclosure are separate decisions. If the model cannot see images, offer a selected vision model or local metadata only. |
| Built-in client tool | Model proposes `generate_image` or `edit_image`. Rust resolves the pinned image profile and performs a separate API request. | Display sanitized prompt, source previews, mask, destination, number of images and estimated charge before the request. |
| Hosted provider tool | Provider can generate within its own response, possibly emitting partial images. | If it can spend before client interception, require an up-front scoped grant or omit the hosted tool and offer client execution. |
| Result | Decode into bounded private storage, produce a thumbnail, retain MIME, dimensions, model, receipt and usage. Return handle and summary. | No automatic workspace write or automatic transfer to a second model. Require explicit destination and conflict handling for save. |

Use a streaming decoder or bounded private spool. Enforce compressed byte and decoded pixel limits before allocating full buffers, including frames, masks and malformed dimensions. Normalize orientation and strip sensitive metadata on outbound derivatives where feasible. Show the actual derivative before upload. Avoid sending pixels back through a text model as base64. Reuse authorized artifact handles. Keep temporary previews replaceable and discard partial files on cancellation after preserving any paid-job receipt. Signed URLs and media endpoints get the same secret and origin checks as other tools.

For huge pictures, offer downsample, crop or tile preview. Use host image codecs on Android where possible. Require a matching mask geometry and an explicit choice of original versus derivative. Track whether editing continues a provider-native media session or uploads again. Never claim a text redactor strips secrets visible in screenshots. Give the user a crop/redact step or a no-upload mode.

## Native, Code and Hybrid modes

Ordinary calls are the baseline. In **Code** mode expose workflow tools plus essential discovery and user interaction. **Hybrid** keeps frequent direct calls beside a single workflow entry. A user can lock any mode per model. Start with Native and enable Hybrid by default only for model/host combinations where measurements justify it.

A workflow combines discovery results, data selection and calls in one model response. Individual service calls and billable operations still count. Example of proposed Rhai input using a previously authorized symbol and a read-only search:

```rhai
let hits = call("workspace.search", #{ text: "SessionId", limit: 30 });
let paths = [];
for hit in hits.matches {
    if hit.path.ends_with(".rs") && !paths.contains(hit.path) {
        paths.push(hit.path);
    }
}
return paths;
```

This is illustrative syntax. Pin and test the actual standard library and exposed functions before publishing examples. Keep error reporting small, attach source spans and return work already completed. Use a built-in Rust operation for expensive transforms. Compare against a bounded structured JSON plan with typed filters and conditions if models produce invalid scripts.

### Runtime limits

- Evaluate scripts only on a bounded worker isolated from async I/O and the UI. Rust owns scheduling through bounded messages, following [Rhai’s async guidance](https://rhai.rs/book/patterns/blocking.html). Release resources while waiting where possible. Cancel both the interpreter and native work. Avoid deadlock when all workers await tools.
- Candidate caps per workflow are 100,000 interpreter operations, 30 child calls, four concurrent reads, 60 seconds of execution and 4 MiB of intermediate payloads. Lower these on constrained phones. Also cap source, bytecode/cache entries, depth, generated strings, result bytes and native allocations. Count approval time separately with an expiry. [Operation limits](https://rhai.rs/book/safety/max-operations.html) do not bound native functions or peak process memory.
- Register only necessary operations. Disable imports, dynamic evaluation, recursive workflows, unrestricted file/network APIs and process creation by the interpreter. Do not expose secrets, host objects or stored escape handles. If validated resource isolation is inadequate for a target, disable programmable mode there.
- Every operation passes through the same checks, even inside loops. A denied call cannot be converted to permission by catching the error. No implicit forwarding of raw local output to a service. Recheck any generated arguments and classify outbound data.
- Record per-step stable IDs, status, argument revision and approved effects. Do not restart a partially successful workflow from the beginning. Recover confirmed operations and require review for unknown writes.

**Evidence gate**. Compare Native, Hybrid and Code with identical prompts on a simple read, large local filter, parallel API lookup, permission denial midway and contradictory tool results. Record correctness, generated syntax failures, rejected calls, latency, tokens, peak memory, binary delta and real service requests. A cheaper invalid answer is a failure.
