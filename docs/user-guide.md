# AntiGem Agent 0.1.0 · Standalone guide

[Build and evidence](release.md) · [Command reference](cli.md) · [Offline checks](14-offline-testing.md) · [Recovery](#recover-a-conversation)

Use this guide for the Rust CLI. The reviewed execution target is Linux x86_64. The existing AntiGem app, Go bridge and installed device services have their own release paths. All recorded provider and vendor exchanges in this review used controlled peers.

## Start without an account

Use a Rust 1.85 or newer edition-2024 toolchain, Cargo, a native C compiler and linker. Rust 1.96.0 is the reference build. Prepare the locked dependencies once with `cargo fetch --locked` on an authorized build machine, or supply a populated cache. From the repository root, try the lean CLI first.

```sh
cargo build --locked --offline --release -p antigem-cli --no-default-features
target/release/antigem --version
target/release/antigem replay < examples/replay.json
printf 'Show the review plan' | target/release/antigem preview examples/blank.json
target/release/antigem decode examples/blank.json < sim/cases/chat.json
```

Replay emits ordered JSON events. The last event for this recording is `Completed`. It cannot contact a model or apply a tool. Preview constructs the request locally. Decode reads a synthetic response. The example endpoint is a placeholder. Keep prompts, recordings, previews and redirected output private.

For a synthetic coding task on Linux use `cargo sim case file-turn --seed 37`. The runner owns a temporary project and tests the read, approval, revision check and write there. `cargo sim quick` runs the short regression selection. The [full review](release.md#repeat-the-review) takes longer and uses disk for large disposable stores.

## Choose a binary

| Build | Command from the repository root | What you can use |
| --- | --- | --- |
| Lean | `cargo build -p antigem-cli --release --locked --offline --no-default-features` | Replay, profiles, preview, decoding, catalog metadata and local session, resource, memory, portable conversation and host controls |
| Default | `cargo build -p antigem-cli --release --locked --offline` | Adds direct API calls, Linux workspace operations, supervised jobs, media, MCP client, structured workflows, package inspection and child coordination |
| Full | `cargo build -p antigem-cli --release --locked --offline --all-features` | Also includes Rhai, both ACP roles and Agent MCP |

Cargo places each selection at the same path. Run `target/release/antigem --version` after building. The JSON shows OS, architecture, compiled features, effective Linux entry points, local schema and contract versions. `--help` is a command reference across builds. Examples below use `antigem` for that executable.

## Configure a provider

You can inspect every step offline. Use a new private directory for settings and keep it outside untrusted workspaces. Replace the example URL and model only when you know the destination and have an appropriate account. Use a new output filename for each edit.

```sh
antigem profile coding https://example.invalid/v1/chat/completions my-model > coding.json
antigem set coding.json /recovery/max_retries 0 > reviewed.json
antigem capabilities reviewed.json
printf 'Describe the change before editing' | antigem preview reviewed.json
```

The preset controls instructions and tool exposure. Choose blank for plain text, review for inspection or coding for edits subject to approval. The [provider guide](provider-guide.md) covers endpoint, account, model, credential handle, dialect, request framing and price configuration. The 338 catalog IDs provide routing metadata. No catalog row promises live access. There is no subscription-token borrowing or sign-in fallback.

For an authorized real request use `antigem chat PROFILE` in a trusted terminal. Check the destination, account, application headers, serialized body and spending assumptions. Enter credentials only at the hidden prompt. Never put a key in a command, URL, file, message or captured terminal session. Only `send` releases the reviewed request. Prices can be unknown. A dropped reply may still be billable.

During a request, `stop` interrupts, `wait` grants one extension, `off` disables the remaining retries and `retry` accepts a pending retry. See [request recovery](15-api-recovery.md). A new account, endpoint or payload needs fresh consent.

## Work on a Linux project

Use a project you control. Keep a private, owner-only state directory outside the project, on the same local filesystem. The Linux workspace requires handle-relative access and atomic exchange for writes. Save editor buffers first. Other writers and divergent buffers can invalidate a review.

1. Start with `antigem code PROFILE ROOT` for local reads without editing. Supplying a root grants eligible project reads.
2. For durable coding, create a new directory with mode 0700 and use `antigem code PROFILE ROOT PRIVATE`. Treat the database, journal, preimages and artifacts as confidential. The CLI relies on local access controls.
3. Inspect each request and each proposed diff. A file change needs `approve`. Use `deny` to refuse it. Sharing a tool result with a provider is a separate decision. An intervening edit requires a new review.
4. If interrupted, preserve the project and state directory. Inspect the original session, file and checkpoint before resuming. An unknown effect is never permission to repeat it.

## Optional features and how to turn them off

| Surface | Controls and boundaries |
| --- | --- |
| [Permissions, hooks and jobs](policy-guide.md) | Start with the restrictive policy. Approve registered programs individually. Withdraw the program or omit the jobs feature. A trusted external program has its own OS access. |
| [Media](media.md) | Use a separate media profile and review uploads, estimates and edits. Omit the media profile or feature to disable generation. Preserve uncertain job IDs. |
| [History, memory and private side questions](context-cli.md) | Inspect memory settings and select Off to stop learned-memory use. Omit `--side` to disable the optional route. A side question has a separate transient context and can incur upstream retention and cost. |
| [MCP client](mcp-client.md) | Omit `--mcp`, disconnect a server or revoke its grants. Review discovery separately from each operation. |
| [Workflows](workflows.md) and [packages](packages.md) | Omit `--workflows` to return to Native and `--packages` to leave package context disabled. Inspect before activation. Rhai is an additional build feature. |
| [Children](delegation.md) and [native adapters](native-adapters.md) | Omit `--agents` or disable a role. Stop children through the original coordinator. App-native services require host implementations. |
| [ACP agent](acp-agent.md), [ACP client](acp-client.md), [Agent MCP](agent-mcp.md) | Enable only the selected CLI feature and role. Stop new admissions, revoke capabilities and reconcile outstanding deliveries before closing a service. External executables and editor services have independent authority. |
| [Portable conversations](portable.md) | Preview the destination and exact missing activity. Decline or freeze to stop a switch. A rate limit never changes the selected account. |
| [Linked host contracts](hosts.md) | Keep capabilities disabled unless the owner has verified the resource. Local registration cannot make a remote connection. Never resend a failed linked operation locally. |

## Recover a conversation

```sh
antigem sessions PRIVATE list
antigem sessions PRIVATE inspect ID
antigem sessions PRIVATE history ID
antigem sessions PRIVATE events ID 0
antigem sessions PRIVATE check
```

Look for the original host, account, queue count, last event and active request. `antigem resume PRIVATE ID PROFILE ROOT` restores a Linux coding session with the matching profile and workspace. For an unknown upload or effect verify the result at that destination first. Only record `applied` or `not-applied` when independently confirmed. The [CLI recovery section](cli.md) explains the risk of abandoning unresolved work.

Before changing versions, stop every writer and save a protected backup of the entire state directory. Keep the matching executable, profile and checkpoints with it. Opening a store may upgrade it. An older client can refuse a newer schema.

For a readable recovery copy, use the compatible CLI and a new private output file. The last line must state the number of entries. A failed command or missing footer means the copy is incomplete. These commands assume a Unix shell and previously unused filenames.

```sh
umask 077
set -C
antigem sessions PRIVATE transcript ID > history.txt
antigem sessions PRIVATE export ID > journal.jsonl
```

`transcript` groups fragments and checks complete text. It labels incomplete answers and omissions, suppresses tool and artifact payloads and limits one reconstructed message to 256 KiB. Privacy filtering cannot detect every private value. The JSON Lines export is more detailed and more sensitive. Both are for the authorized owner. Neither file restores grants, binary attachments, the queue or a live provider continuation. Keep the original store. For an ACP-owned session use [operator recovery](acp-agent.md) with its exact settings.

To roll back, restore the compatible closed-store backup into another protected directory. Verify it with the older binary before using it. Retain the newer store separately. Never lower a schema number by hand. A restored queue can describe work that already occurred after the backup. Reconcile before sending anything.

## Resource expectations

Balanced defaults to a 64 MiB tracked pool, including protected control space. The OS can report higher memory. SQLite, media buffers, external programs and retained artifacts have distinct costs. Inspect `antigem resources PRIVATE show`, page history, trim optional features and protect free disk space. The [release measurements](release.md) distinguish process peaks from charged capacity and synthetic usage from actual bills. They do not establish phone memory, battery use or provider speed.
