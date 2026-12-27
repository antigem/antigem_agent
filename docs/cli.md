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
