# Desktop CLI

The [host controls](hosts.md) show the policy matrix, register a local session and disable individual capabilities.

Use [portable conversations](portable.md) to preview a change of agent, preserve a queued request on its original account and reconcile a missing handoff receipt with `antigem thread`.

Check compiled features and schema with `antigem --version`. Build with [the workspace instructions](../README.md#build-and-replay). Commands below assume the resulting `antigem` binary is on the path. The [evidence log](../evidence.md) distinguishes offline coverage from live interoperability.

## Inspect a request without network access

```sh
printf 'Only this' | antigem preview examples/blank.json
antigem decode examples/blank.json < sim/cases/chat.json
antigem profile coding https://example.invalid/v1/chat/completions my-model > coding.json
antigem set coding.json /recovery/max_retries 0 > strict.json
antigem set strict.json /recovery/first_event_timeout_ms 180000 > slow.json
antigem set slow.json /recovery/on_network_error '"ask"' > ask.json
cargo sim case api-recovery --seed 37
```

`profile` accepts blank, review or coding. Pass the complete operation URL. Use a separate output file when editing. `set` takes an existing JSON pointer and a JSON value. It validates the result and increments the revision. Keep profile files private and outside untrusted projects. Never put credentials in arguments, static headers, prompts or saved configuration.

Blank omits every source except current text. For other presets, edit `base` or set it to null. Sources are ordered inline records with `id`, `kind`, `enabled`, `required`, `revision` and `text`. A missing enabled required text fails. Personal and guidance text use the system role. Project, environment, memory and history text use the user role. These fields do not trigger file reads. The input estimate uses roughly one token per three serialized bytes. The output reserve protects estimated context space and does not limit provider charges.

See the [provider guide](provider-guide.md) for other dialects, route editing, credential binding, quotas and the offline catalog.

## Direct chat with explicit authorization

`antigem chat PROFILE` accepts one message in a trusted interactive terminal. It prompts for an ephemeral bearer credential with echo disabled when the profile has a credential handle. Set `credential` to JSON null only for an intentionally unauthenticated endpoint. HTTPS uses bundled WebPKI roots. Plain HTTP is limited to numeric loopback. The client refuses redirects and embedded credentials. Use the route editor for query parameters or opt-in gzip. It neither reads proxy variables nor invokes an external CLI.

Inspect the endpoint, account, application headers, serialized body and limits. Type `send` only if you authorize the transfer and possible charges. Approval expires after five minutes. HTTP framing, the host authority header and the actual bearer value are generated at dispatch. Text output is screened by complete records under the host event limit. Keep secrets out of inputs even with screening enabled. Prices are unknown unless configured. A lost response can still be billed.

During a request enter `stop`, `wait` (one 60-second extension), `off` (disable remaining retries) or `retry` (approve a pending retry). A policy mode is `off`, `ask` or `safe_automatic`. Optional stage timers use null for off and positive milliseconds otherwise. The overall and attempt timers are finite. The maximum is 32 additional attempts and 24 hours overall. A temporary pre-upload connection failure can qualify for retry. This custom Chat Completions route assumes no deduplication or refresh guarantee. It reports uncertain delivery after upload begins and never replays based on status alone.

To exclude network dispatch, build with `cargo build --locked --offline --release -p antigem-cli --no-default-features`. Preview, decode and replay remain available.

## Review a coding turn on Linux

Use a trusted project that you control and a separate private directory on the same filesystem. Passing a root grants local reads of eligible files. Omitting the private directory disables edits. Keep the profile outside the project. Blank mode is for the chat command. A Review profile keeps reads and questions only.

```sh
antigem code coding.json /path/to/project
antigem code coding.json /path/to/project /path/to/private-state
```

The private directory must already exist, be owned by your user, have mode 0700 and sit outside the project. An unsuitable directory stops setup. Omit it to continue read-only. This adapter uses Linux openat2 and atomic rename exchange. No fallback to unrestricted path access is attempted. Use a local filesystem with normal Unix semantics, no hostile concurrent writers and no divergent editor buffers. The CLI cannot see unsaved changes. A file changed after approval requires a fresh review.

- Review each provider request, including tool results. Enter `send` to release only that request. Enter `stop` to stop. A model can propose list, search, read, question or an exact one-file substitution. Commands require a separately granted [owner policy](policy-guide.md). No automatic commits are available.
- Inspect the target, expiry and unified diff. Enter `approve` for this operation only. Enter `deny` to return a refusal. A question is a separate interaction. Checkpoints are private, unencrypted preimages and receipts. Protect and retain the private directory for recovery. An uncertain edit requires inspection of both file and journal before further changes.
- Reads cover regular single-link UTF-8 files up to 512 KiB. Reads use 1-based inclusive lines, return up to 16 KiB of text and report truncation. Results are capped at 32 KiB. Narrow the range or split an oversized line manually. Listing has a 10,000-entry and 1 MiB name budget. Search is literal and stops at 1,024 candidate files or approximately 8 MiB. Incomplete scans report partial results.
- Filters exclude hidden paths, protected names, generated directories, symlinks, nested repositories, separate mounts and common secret patterns. Ordinary ignore rules are supported conservatively. Negations do not reopen excluded files. Files with sensitive values are withheld. Review every disclosure because heuristics cannot recognize all private information.
- The writer requires a successful read, current revision, unique match, private journal, owner-writable regular file and a parent directory protected from other writers. It refuses unsupported permissions and extended attributes. It synchronizes the preimage before replacement and records the resulting revision. A noncooperating same-user process can still race an edit. The adapter checks the displaced inode and preserves unresolved state for review.

For a credential-free terminal exercise on Linux, run `cargo build --locked --offline` then `python3 sim/terminal.py`. The helper starts only the local CLI and an ephemeral loopback HTTP peer in a disposable project. `cargo sim phase P03` runs the Rust file tests.

## Save and reopen a session

On Linux, pass the private state directory to `code` to use Rust-owned SQLite history and a separate edit journal. Keep the printed session ID. Keep the original profile revision and exact endpoint. A changed root, account or profile requires a new binding. Plain `chat` and `code` without a state directory remain volatile.

```sh
antigem sessions PRIVATE list
antigem sessions PRIVATE inspect ID
antigem sessions PRIVATE history ID
antigem sessions PRIVATE history ID before 51
antigem sessions PRIVATE events ID 0
antigem sessions PRIVATE event ID 12
antigem sessions PRIVATE fork ID
antigem sessions PRIVATE transcript ID
antigem sessions PRIVATE export ID
antigem resume PRIVATE ID PROFILE ROOT
```

The history cursor is a message position. Event queries take an exclusive sequence cursor, or one exact sequence for `event`. Oversized details can be retrieved by sequence. On a new turn the CLI shows recent history and offers to include a bounded excerpt. Review the serialized disclosure. A fork retains its own history and references to the same stored objects. It does not revert files. The [recovery transcript](user-guide.md#recover-a-conversation) emits screened, indented text. Export emits JSON Lines to standard output and can include sensitive material. It identifies artifacts by reference. Keep the private files if you need the underlying bytes.

**After an interruption**, inspect the last events and the file or provider state first. Resuming fences older writers. A confirmed unsent boundary can be previewed again. A lost upload or uncertain change blocks new work. To record what you confirmed, run `antigem sessions PRIVATE resolve ID applied` or use `not-applied`. If a status check is impossible, `abandon` acknowledges the risk and opens the session for a new request. None of these operations repeats the previous request or edit. A rejected credential, new prompt or new target always needs fresh authorization.

Use `antigem sessions PRIVATE check` to check SQLite integrity. Keep a private backup of the whole directory with writers closed before migration. Use the version that understands the current schema to export a readable history before rolling back. A downlevel writer refuses a newer schema. Restore a compatible backup in a separate directory to avoid discarding newer work. Never copy a live SQLite file to another device.

`antigem sessions PRIVATE delete ID confirm` deletes an idle conversation with no queued messages. `antigem sessions PRIVATE collect` removes eligible orphaned artifacts after the grace period. Checkpoints, other forks, exports, backups and provider-side records are independent. Local deletion cannot erase those copies.

## Workflows

Native remains the default. Use `--workflows CONFIG` in a durable Linux coding session to select Code or Hybrid per model. The standard build supports structured plans. Build with `--features rhai` to enable the optional script interpreter. See the [workflow guide](workflows.md) for examples, limits and step receipts.

## MCP client

Use `--mcp SERVERS` with a durable Linux coding session. The [MCP client guide](mcp-client.md) covers connection approval, credential sources, tool discovery, change notifications and prefix inspection. The [example](../examples/mcp.json) starts disabled.

## Context and side questions

The [context CLI](context-cli.md) covers context selection, history tools, compaction, memory review, deletion and optional extraction. The built-in memory mode is off. Use `--side SIDE_PROFILE` with `chat`, `code` or `resume` to select a separate model for `/btw`. Side content stays volatile until an explicit selection and promotion.

## Delegation

Use the [child-session guide](delegation.md) for editable roles, selection, per-child control, expenditure, event subscriptions and interrupted task recovery. Add `--agents FILE` to durable Coding sessions or run `antigem agents PRIVATE ROOT FILE` independently. The [example](../examples/agents.json) uses reserved sample endpoints.

## Packages

The [package guide](packages.md) walks through local and remote inspection, scoped installation, skill discovery, per-component approval, revocation and rollback. A coding session uses a package library only when launched with an explicit `--packages` selection. Keep that library in the same private state directory.

## Media

The [image guide](media.md) covers local import, projection, masking, generation, editing, receipts and reviewed recovery.

## Memory and storage

```sh
antigem resources PRIVATE show
antigem resources PRIVATE preset compact
antigem resources PRIVATE set /resources/history/visible_messages 80
antigem resources PRIVATE reset /resources/history
antigem resources PRIVATE reset
```

Use `compact`, `balanced` or `roomy`. Selecting a preset starts a new editable configuration. Settings persist as the versioned preset and explicit JSON-pointer overrides. The resolved output includes field ranges, current process usage, peak tracked bytes, pressure, pending decreases, per-chat totals and disk use. Values ending in MiB and KiB are binary units. Increasing the host ceiling cannot override a smaller provider limit. The manifest shows both response limits. Protocol maxima still apply. Settings for later optional modules take effect when their corresponding consumer is enabled.

Within a coding turn, enter `/resources` for live counters. After saving changes in another terminal use `/reload`. Active reservations are allowed to drain. Connection-specific SQLite settings apply on the next open. The pool protects control capacity for decisions, cancellation and receipts. Reducing cache size cannot delete history. Requests too large for safe preparation fail locally. Eligible prepared payloads above the spool threshold are copied into private temporary storage and checked byte for byte before preview. A volatile request stays in memory.

The [memory policy](16-memory-budget.md) specifies the limits. Actual process memory also includes allocator, OS library and other costs. See [the measured workloads](../evidence.md) before choosing a preset.
