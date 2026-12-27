# Desktop CLI

Build with [the workspace instructions](../README.md#build-and-replay). Commands below assume the resulting `antigem` binary is on the path. The [evidence log](../evidence.md) distinguishes offline coverage from live interoperability.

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

## Direct chat with explicit authorization

`antigem chat PROFILE` accepts one message in a trusted interactive terminal. It prompts for an ephemeral bearer credential with echo disabled when the profile has a credential handle. Set `credential` to JSON null only for an intentionally unauthenticated endpoint. HTTPS uses bundled WebPKI roots. Plain HTTP is limited to numeric loopback. The client refuses redirects, embedded credentials, query strings and compressed responses. It neither reads proxy variables nor invokes an external CLI.

Inspect the endpoint, account, application headers, serialized body and limits. Type `send` only if you authorize the transfer and possible charges. Approval expires after five minutes. HTTP framing, the host authority header and the actual bearer value are generated at dispatch. Text output is screened by line, with a 128 KiB line limit. Keep secrets out of inputs even with screening enabled. Prices are unknown. A lost response can still be billed.

During a request enter `stop`, `wait` (one 60-second extension), `off` (disable remaining retries) or `retry` (approve a pending retry). A policy mode is `off`, `ask` or `safe_automatic`. Optional stage timers use null for off and positive milliseconds otherwise. The overall and attempt timers are finite. The maximum is 32 additional attempts and 24 hours overall. A temporary pre-upload connection failure can qualify for retry. This custom Chat Completions route assumes no deduplication or refresh guarantee. It reports uncertain delivery after upload begins and never replays based on status alone.

To exclude network dispatch, build with `cargo build --locked --offline --release -p antigem-cli --no-default-features`. Preview, decode and replay remain available.

## Review a coding turn on Linux

Use a trusted project that you control and a separate private directory on the same filesystem. Passing a root grants local reads of eligible files. Omitting the private directory disables edits. Keep the profile outside the project. Blank mode is for the chat command. A Review profile keeps reads and questions only.

```sh
antigem code coding.json /path/to/project
antigem code coding.json /path/to/project /path/to/private-state
```

The private directory must already exist, be owned by your user, have mode 0700 and sit outside the project. An unsuitable directory stops setup. Omit it to continue read-only. This adapter uses Linux openat2 and atomic rename exchange. No fallback to unrestricted path access is attempted. Use a local filesystem with normal Unix semantics, no hostile concurrent writers and no divergent editor buffers. The CLI cannot see unsaved changes. A file changed after approval requires a fresh review.

- Review each provider request, including tool results. Enter `send` to release only that request. Enter `stop` to stop. A model can propose list, search, read, question or an exact one-file substitution. No commands or automatic commits are available here.
- Inspect the target, expiry and unified diff. Enter `approve` for this operation only. Enter `deny` to return a refusal. A question is a separate interaction. Checkpoints are private, unencrypted preimages and receipts. Protect and retain the private directory for recovery. An uncertain edit requires inspection of both file and journal before further changes.
- Reads cover regular single-link UTF-8 files up to 512 KiB. Reads use 1-based inclusive lines, return up to 16 KiB of text and report truncation. Results are capped at 32 KiB. Narrow the range or split an oversized line manually. Listing has a 10,000-entry and 1 MiB name budget. Search is literal and stops at 1,024 candidate files or approximately 8 MiB. Incomplete scans report partial results.
- Filters exclude hidden paths, protected names, generated directories, symlinks, nested repositories, separate mounts and common secret patterns. Ordinary ignore rules are supported conservatively. Negations do not reopen excluded files. Files with sensitive values are withheld. Review every disclosure because heuristics cannot recognize all private information.
- The writer requires a successful read, current revision, unique match, private journal, owner-writable regular file and a parent directory protected from other writers. It refuses unsupported permissions and extended attributes. It synchronizes the preimage before replacement and records the resulting revision. A noncooperating same-user process can still race an edit. The adapter checks the displaced inode and preserves unresolved state for review.

For a credential-free terminal exercise on Linux, run `cargo build --locked --offline` then `python3 sim/terminal.py`. The helper starts only the local CLI and an ephemeral loopback HTTP peer in a disposable project. `cargo sim phase P03` runs the Rust file tests.
