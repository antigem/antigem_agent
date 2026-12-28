# 14 · Testing without API keys

[Roadmap](../ROADMAP.md) · [Acceptance cases](12-acceptance.md) · [First coding turn](../examples/first-turn.md) · [Scenario recipes](../examples/offline-scenarios.md)

**P01–P20.** Use the [workspace setup](../README.md#build-and-replay), then run the commands below. Selectors for cases or phases still on the roadmap fail until registered. Reports under `target/sim` include only implemented features. The release selector is an offline check.

The required tests should work on a disconnected development machine with no provider credentials, CLI logins, installed agents or downloaded models. Keep the actual Rust logic under test. Substitute only the outside participant or the specific failure being investigated. A model that always replies “done” cannot demonstrate that an edit happened.

## One way to run the suite

Use the workspace-local Cargo alias named `sim` targeting a development-only Rust runner. The repo should document one setup step for a supported Rust toolchain, lockfile and cached or vendored dependencies. All invocations use locked offline dependency resolution after preparation. Missing dependencies produce a setup error with the missing package name. The runner never fetches them. Include all synthetic examples locally.

| Command | Use it for |
| --- | --- |
| `cargo sim list` | Show available scenarios, phases, prerequisites, expected effects and coverage gaps without starting peers. |
| `cargo sim quick` | Short development loop. Replay a successful turn, a refusal, cancellation, duplicate delivery and an outbound-data check as supporting phases land. |
| `cargo sim phase P09` | Run one phase, its shared prerequisites and regressions affecting that path. Select any implemented phase by ID. |
| `cargo sim case api-recovery` | Replay [A22 timeout, slow-stream and retry cases](../examples/offline-scenarios.md#api-recovery) on virtual time. Report coverage separately per available adapter. |
| `cargo sim case handoff-round-trip --seed 37` | Reproduce one scenario with a fixed schedule and synthetic data. |
| `cargo sim all` | Run the cumulative required offline suite for the selected build, including codec, store, policy, tools, coordinator and protocol cases. Report disabled targets and unavailable evidence. |
| `cargo sim stress` | Run bounded larger workloads, restart sweeps and concurrency permutations, reporting the actual work and resource limits used. |
| `cargo sim release` | Run **all** and **stress** for the declared release scope. Produce the P20 offline report in one invocation. Never publish artifacts or contact a provider. |

Use the same case IDs in local development and future CI. A default invocation without arguments should select **quick**. No flag on this runner should switch to a real API. A separate, explicitly authorized evaluation path may later exercise a local model or a live provider.

The simulator uses the optimized release profile for comparable process measurements. Run `cargo sim all` for the cumulative non-stress cases or `cargo sim case long-chat` for the separate [B11 comparison](../examples/long-chat.md). The latter includes five matched waves and over six minutes of deliberate real-clock settlement. On Linux allow at least 1,200 MiB of free temporary space. The separate huge-entry test streams 600 MiB of synthetic data into private files. A memory-backed temporary filesystem counts against host capacity.

Phase P04 uses simulated failure callbacks, controlled helper exits and a real SQLite page ceiling. The release runner starts isolated copies of its own executable for measurement and termination tests. It never dispatches arbitrary commands from fixtures. The [terminal smoke test](cli.md#review-a-coding-turn-on-linux) and [Android cross-compilation probe](../sim/android-probe.sh) are separate. Neither is device evidence.

### Adding a feature

1. Register the scenario under its owning phase with a stable ID, prerequisites, build features, transport and relevant [acceptance or workload IDs](12-acceptance.md). Reuse a [worked recipe](../examples/offline-scenarios.md) where possible.
2. Add a normal case, one denial or error, and a lost-reply case if the feature can produce an effect. Declare expected request and effect counts. Keep synthetic fixtures small and generate large inputs from a seed.
3. Include the case in its phase and the cumulative suite automatically. Tag an inexpensive representative for **quick**. Reserve large permutations for **stress**. A dependency cycle, duplicate ID or missing mandatory mapping is a runner error.
4. When authorized to test, run the smallest relevant selection first. Preserve a failing seed and scenario revision. Only change an expected outcome when the intended contract changes and the reviewer can see why.

## How the simulation works

| Stage | Production code being exercised | Synthetic participants |
| --- | --- | --- |
| P01 · Engine | Receipt handling, ordering, cancellation, state transitions and budgets | Scripted model decisions, in-memory store, virtual clock, bounded event consumer |
| P02 · Transport | Prompt assembly, JSON serialization, headers, HTTP client, streaming decoder and retry policy | Independent byte fixtures and a process-local HTTP peer. Only controlled loopback if real socket behavior is required. |
| P03–P04 · Effects | Workspace restrictions, file versions, patch application, persistence and recovery | Generated files, private SQLite database, scripted approvals, injected failures and restarts |
| P05–P11 · Capabilities | Provider adapters, image handling, hook rules, memory, MCP discovery, workflows and package inspection | Frozen catalog subset plus complete ID inventory, scripted provider servers, small media fixtures, fake MCP peers and local archives |
| P12–P19 · Coordination | Actual scheduler, route selection, ownership, grants, protocol parsers, transfer and retry decisions | Scripted Rust model replies, native backend peers, ACP client and agent, MCP callers and isolated host identities |
| P20 · Evidence | Same released feature selections where applicable, with separate resource measurements | Fixed regression corpus, seeded perturbations and large generated workloads |

### Safeguards against accidental spending or access

- Construct an isolated test host. Never read real user profiles, API keys, proxy settings, OS credential stores, Git credentials, agent homes, personal chats or app databases. Supply temporary HOME, configuration, cache, workspace, vault and output roots. Use fixed sentinel values for secret fields. Pass only required environment variables to a child fixture.
- Replace all outbound service factories, including catalog updates, client telemetry, OAuth refresh, plugin discovery, embeddings, background summaries, external tools and image uploads. Unknown destinations and unexpected requests fail immediately. A request to a provider's public origin must never leave the machine, even after a redirect or retry. Fail the run for an attempted escape even if the engine handles the error.
- Prefer in-memory channels and byte streams. Where transport behavior needs sockets, bind only a per-run loopback endpoint with an ephemeral port. Pin the destination and disable proxy and DNS fallback. Treat every other address, including other local services, as external. Use independent network isolation in the designated CI environment. Record which isolation controls were actually active.
- Use recording executors for destructive commands and package scripts. Only a harness-owned, harmless helper process may exercise real process lifetime or stdio. No vendor CLI, install command or shell input from a scenario may execute. Never require a code checkout containing the user's work.
- Keep test hosts, bypasses, credentials, scenarios and helper binaries outside the production dependency graph. A normal user profile cannot select a simulation-only approval policy. P20 checks the release artifact separately.

## Scenario contract

Each versioned case should declare the following data. Store examples as reviewed data files once implementation starts. Keep the scenario language small and declarative.

| Field | Meaning |
| --- | --- |
| ID, revision, owner phase, tags | Stable lookup, related A/B cases and needed capabilities |
| Initial state | Synthetic files and grants, account labels, user prompt, selected roles, clock, cost table and allowed operations |
| Peer expectations | Expected requests by caller, method, route, headers, body fields, tool IDs, message order, forbidden fields and maximum count |
| Replies | Raw frames, status codes, chunk boundaries, partial images, error bodies, cancellation acknowledgments and usage |
| Decisions | Trusted approval, refusal, account selection, permission change, user edit or timeout at a named event |
| Schedule | Seed, barriers between independent actors, virtual deadlines, fault positions and a bounded step limit |
| Assertions | Required event ordering, exact effect and retry counts, final files, database state, data exclusions, accounting, cleanup and forbidden calls |

The peer checks the actual request **before** releasing the next answer. For example, it may propose a patch only after seeing the right text under the right tool-call ID. An unexpected field, exhausted script, unmatched expectation, late side effect or unused required step fails the case. Match concurrent events using causal constraints per actor. Do not impose a single total order on independent children.

Use expectations authored separately from the production serializer and parser. Include deliberately wrong envelopes and a self-test that catches an unexpected request. Compare effective JSON fields where ordering is irrelevant. Compare raw application bytes where ordering matters for a cached prefix. Normalize only declared volatile fields, retaining their identity relationships. Snapshot changes require human review.

Use a virtual clock for backoff, rate limits, approval expiry and reconnect deadlines. Inject faults at named event boundaries instead of sleeping for an arbitrary duration. Record the seed **and** actual scheduling decisions. Use real monotonic timing for performance. A fast virtual timeout is not a latency measurement.

## Provider matrix

Use the [inventory](../research/providers.md) to drive a data-based matrix. Maintain a compact, pinned, license-attributed machine-readable fixture at P05. Its inputs are selected, non-secret route metadata and synthetic configurations. The existing Markdown ledger is the planning baseline. A refresh is an explicit maintenance action outside the offline run.

1. **Every ID** gets an inventory check. Resolve aliases, chosen operation, model type, route priority and auth template. Preserve v1-only, v2-only and opt-in lists. A missing or unsupported route gets an explicit disposition. No network probe.
2. **Every supported dialect** gets independently written raw request and success/error response examples. Reuse one protocol peer across providers. Exercise both streaming and non-streaming where supported.
3. **Every exception** gets an overlay case for additional headers, deployment paths, reasoning fields, role conversions, response shape or credential binding. Include a fully custom URL and unknown model absent from the catalog.
4. **Every unsupported feature** gets a refusal or explicit partial-support case. Declaring an unsupported route accurately passes its classification check while leaving wire compatibility unverified.

| Peer | Minimum positive path | Failure or edge case |
| --- | --- | --- |
| Chat Completions | Incremental text, multiple indexed calls and matching results | Split argument, interleaved IDs, usage twice, incomplete terminal marker |
| Responses | Typed items, tool-call output, continuation reference, completion | Item finished but response incomplete, duplicate event, lost receipt |
| Anthropic Messages | System blocks, content IDs, multiple tool uses, results and cache controls | Wrong result grouping, interrupted block, missing required continuation data |
| Gemini | Parts, function response ordering, images and opaque continuation fields | Blocked content, unsupported media, stale continuation |
| Images | Tiny valid image, mask, previews, asynchronous job receipt | Oversize dimensions, truncated response, cancellation after simulated charge |
| Cloud and other dialects | Explicit region, tenant, deployment, mock auth and operation-specific body | Wrong destination, expired session, hidden capability or missing configuration |
| Custom endpoint | Approved headers, typed JSON patches and user-defined response mappings | Conflicting auth, forbidden redirect, bad mapping or injected secret |

For each applicable transport include malformed input, invalid credentials, expired synthetic tokens, failed refresh, 429 with backoff, server error, dropped connection before dispatch and after acceptance, cancellation, body size limits and a slow consumer. Count attempts. A simulated 401 should not trigger an actual sign-in flow. Track catalog coverage, serializer coverage, simulated round trips and live evidence separately.

## Testing the combinations

Beginning at P04, include [A23 and B11](../examples/long-chat.md). Put small deterministic reservation, paging and pressure cases in the phase suite. Put the full million-message comparison and oversized data in stress and release runs. Keep the fixture generator and the measuring process outside the measured engine. Require actual process observations independently of internal counters. Until the cases are implemented, leave them explicitly planned.

Start with one clean case and one refusal per feature. Run mandatory fault cases for every effectful route. For cold and warm sessions vary provider family, host, authorization, context size, transport, interruption point and optional feature state. Use pairwise selections for low-risk combinations. Enumerate high-risk intersections explicitly, including approval plus policy revocation, crash plus uncertain write, child plus changed account and side question plus pending tool call.

- **Crash sweep**. Interrupt before and after dispatch, intent persistence, effect completion, receipt save, usage settlement and queue release. Reopen from disk with fresh engine state. A separate synthetic peer retains the remote ledger so a duplicate charge is observable. Controlled termination of a disposable test process tests stronger failure semantics than dropping an in-memory object. Label the two separately.
- **Privacy sweep**. Place different unique canaries in a private file, fake credential, side conversation, child-only source and hook response. Check outgoing bytes, related events, logs, exports, memory, derived summaries and reopen results. Assertions must report the sink and case ID without printing the canary. Treat capture by the authorized fake endpoint separately from a forbidden leak.
- **Stress sweep**. Generate 100K, 500K and 1M token-equivalent histories, thousands of tools, bursts of thousands of events per second, many images and 100 queued children with a low active limit. Report actual bytes, estimated or measured tokens, peak active tasks and achieved event rate. Do not inflate provider windows or require 100 simultaneous processes. Bound memory, disk, time and workers. Mark reduced workloads explicitly.
- **Replay regressions**. When a seeded run fails, retain the minimal synthetic input, failing schedule and expected behavior as a named case. Reproduce it before fixing the implementation. Keep it in the relevant phase and cumulative suite.

## Results and release policy

Print a concise per-case result and a machine-readable local report. Include build revision, active capabilities, fixture revision, seed and schedule, observed assertions, first mismatch, external attempts, simulated requests, simulated charges, effects, cleanup status and the exact replay invocation. Store only synthetic data. A failing case must exit unsuccessfully. A skipped required case, no matching scenario or absent required fixture cannot yield a passing summary.

Keep **planned**, **passed offline**, **failed**, **blocked**, **out of scope** and **externally confirmed** distinguishable. Track external confirmation independently of offline results. A core-only build can exclude optional modules if the report names them. A release claiming an optional feature needs its applicable cases. Keep separate host evidence for the Kotlin adapter, device lifecycle and Go bridge where available.

For example, an entry for a streaming model could have **catalog decoded**, **simulated tool call passed**, **live tool call unconfirmed** and **image editing unsupported** at the same time. Keep a separate denominator for each feature and evidence type. A new catalog snapshot must not upgrade any live status. Reject an offline release report that treats unexecuted required cases as passes.

| Evidence | What it can establish | Remaining unknown |
| --- | --- | --- |
| Required offline simulation | Controlled protocol handling, policy decisions, state transitions, local effects, budgets, recovery and resource behavior on the measured host | Actual model choices, vendor drift, production cache hits, real billing and device performance elsewhere |
| Optional local model | How an available model interprets prompts, selects tools and generates workflows under controlled conditions | Behavior of a different model or hosted service |
| Optional authorized live integration | Observed behavior of a specific service, model, account type, host and version | Other routes, future versions and untested combinations |

The required suite cannot depend on either optional path. A missing API token leaves external compatibility unconfirmed. Keep unsupported claims out of release notes and report coverage gaps instead of running paid tests.

### Additional P05 checks

Run `cargo build --locked --offline -p antigem-cli` before using `python3 sim/terminal.py` and `python3 sim/credential.py`. Both use the local Linux debug binary. The second drives a hidden prompt and checks a split synthetic echo, the private store, an export and the trace purge. Running the CLI tests with `--no-default-features` may replace that binary. Rebuild with defaults to restore the terminal surface. After the corresponding release build, `python3 sim/catalog.py` exercises local snapshot review, rejected activation, rollback and profile pinning. No credentials or online discovery are needed.

`python3 sim/protocol_faults.py` runs a deterministic set of truncation, malformed JSON, invalid byte and mutation probes against the release CLI. Some mutations still produce valid records. The check requires safe error exits for the known-invalid set and no panic or false success event on rejected mutations.

### P06 job checks

`cargo sim case recording-executor` and `cargo sim case hook-policy` exercise only the decision path. `cargo sim phase P06` also launches isolated instances of the simulator itself in a disposable workspace. It covers capture, cancellation, timeout, output limits, receipt recovery and descriptor cleanup. The optional system sandbox and a real Git checkout are unnecessary. Build the default debug CLI and release simulator before `python3 sim/jobs.py`. Build the default release CLI before `python3 sim/permissions.py`. The latter is a dry-run test.

### Media regression

Run `cargo build --workspace --locked --offline` before `python3 sim/media_terminal.py`. The CLI uses a separate image profile, the simulator supplies a tiny metadata-bearing PNG and the only peer listens on numeric loopback. The fixture tests approved and denied tool calls, explicit file export, a failed overwrite and asynchronous recovery across processes. `cargo sim case media-pressure` starts an isolated helper and checks both resource accounting and Linux resident peak for the image workload.

## Context and memory

Run `cargo sim phase P08` for scoped memory, selection, paired side-request isolation and pressure. The `cold-budget` tag runs a case in a fresh copy of the optimized simulator. This avoids inheriting a previous fixture’s intentional pressure hold. The separate `volatile-pressure` case deliberately exhausts ordinary capacity and checks that no side payload is spilled. The long-chat stress case also exercises topic-independent history search, compaction and a real loopback side request in every measured process.

Build the default CLI with `cargo build --workspace --offline --locked` before `python3 sim/side_terminal.py`. This harness uses temporary private databases, synthetic data, a pseudoterminal and a loopback peer. It checks the private input route, an alternate Responses-shaped peer, cancellation, expiry, process death, deliberate selection into main and fork queues, memory proposal approval and refusal, post-consent extraction and explicit summary confirmation. Terminal output is transient in the harness. See [operation and retention boundaries](context-cli.md).

## P09 MCP checks

`cargo sim phase P09` covers six MCP cases and their prerequisites. The [client guide](mcp-client.md) describes the two pinned protocol paths and trust boundaries. The fixtures are independent of any installed MCP server. They use the production validator, session grants, protocol clients and request projection.

| Fixture | Behavior |
| --- | --- |
| `mcp-stdio` | Run only this simulator as a digest-pinned helper with a synthetic credential and disposable directory. Test both handshake paths, paginated discovery, notification, cancellation, exit and overlong frame handling. |
| `mcp-http` | Exercise loopback JSON, fragmented SSE, modern subscription and legacy listener, headers, authentication refusal, session deletion and cancellation. |
| `mcp-oauth` | Simulate challenge, resource and issuer metadata, public-client login callback, code challenge validation, access-token issuance and expiration. No browser or public authorization service. |
| `mcp-live-change` | Hold the second Deploy page, pause a streamed call, revoke and connect Notes. The script must make one Notes read and zero Deploy calls. |
| `mcp-scale` | Four servers and 1,000 visible operations. Record ten search timings, result sizes, discovery calls and tracked allocation. A burst of 100 invalidations triggers one complete refresh. |
| `mcp-search-prefix` | Compare 240,000 bytes of stable synthetic history, client search, eager schemas, account change, early instruction edit and a compacted source. Report synthetic cache usage separately from observed equality of bytes. |

Run `cargo test -p antigem-mcp --all-features --locked --offline` and repeat with `--no-default-features` for host-transport coverage. Run `python3 -B sim/mcp_terminal.py` after the default CLI build and `cargo sim phase P09`. This last harness launches two different loopback HTTP peers and checks manual approval, both direct and deferred exposure, a policy denial, revocation during approval, process death after a search result, filtered replies after a write and an image artifact.

For a separate Linux B04 and B05 measurement run `python3 -B sim/mcp_bench.py` after building the release simulator. The outer process observes the matching executable's `VmHWM` at five-millisecond intervals across five interleaved rounds. The synthetic search case also records ten individual call timings per round. The measurements stay under `target/mcp-bench.json`. Run it separately from other commands that write `target/sim/case.json`.

## P10 workflow checks

Run `cargo sim phase P10` for four cases. The production request builder, decoder, engine and workflow runtime drive the fixed B06 corpus. Individual fixture lookups are synthetic, and reported prices use synthetic rates on estimated serialized token counts. The recovery case also uses a real private SQLite store and temporary workspace. The pressure case runs in a fresh process, exercises cancellation at full ordinary capacity and checks worker cleanup.

```sh
cargo test -p antigem-flow --no-default-features --locked --offline
cargo test -p antigem-flow --all-features --locked --offline
cargo build -p antigem-cli --features rhai --locked --offline
python3 -B sim/workflow_terminal.py --rhai
python3 -B sim/workflow_mcp.py
```

The terminal drivers verify per-step approvals, denial through either origin, secret blocking, one-write recovery, old workflow keys and explicitly reviewed transfer to a separate local service. Without the interpreter, use the default build and omit `--rhai` on the terminal driver. See [reproducing the comparison](workflows.md#reproduce-the-comparison).

## P11 package checks

Run `cargo sim phase P11` after fetching the locked dependencies. All sources and peers for these tests are synthetic. Each case checks database integrity and unexpected child processes and files. The [package guide](packages.md) describes the supported subset.

| Case | Coverage |
| --- | --- |
| `package-layouts` | Inspect eleven local layouts including native, portable, vendor and host-only components. Check pasted syntax, reserved names and zero activation. |
| `package-archive` | Reject dangerous tar paths, device types, links, invalid signatures, shell syntax and embedded credentials. |
| `marketplace-review` | Review Claude and Codex entries, pin an approved branch through an in-memory repository peer and block cycles and unauthorized resolution. |
| `package-rollback` | Compare changed endpoints, abort a publish inside SQLite, race two owners, revoke stale tickets, roll back offline and quarantine the suspect revision. |
| `package-index` | Stage 1,000 skills, measure host integration startup and paged search, and inspect the selected body. Record peak memory and serialized page sizes. |

Run `cargo test -p antigem-packages --no-default-features --locked --offline` for additional ZIP, tar, signature, parser, migration and registry checks. With the default workspace binaries built, run `python3 -B sim/packages_terminal.py` to cover the actual management CLI, scoped skill reads, model discovery, a declarative hook, a separately approved loopback MCP service and revocation from another owner while a turn is waiting. The simulated transfer cannot establish real repository or marketplace interoperability.

After building the default release CLI, run `python3 -B sim/packages_example.py` to repeat the published example in temporary directories. It pins the current revision, tries an update, removes the original directory, restores the old revision from local storage and verifies separate permissions, quarantine and removal.

Run `python3 -B sim/packages_archives.py` with the release CLI for 204 truncated or mutated ZIP, tar and gzip tar probes. Some bit changes can preserve valid archives. Check that parsing never crashes, activates a revision or publishes extracted paths in the working directory.

## P12 child sessions

Run `cargo sim phase P12` and `cargo sim release`. The [Linux console and coding commands](delegation.md) use the same coordinator as the Rust simulations. Interactive decisions in the terminal tests use disposable pseudo-terminals. A test that uses a real local HTTP socket needs permission to bind a loopback port. The simulator supplies every model response and does not read a user's account.

| Case | Exercise |
| --- | --- |
| `child-budget-race` | Hold both applicants at a barrier. Change release order using an even or odd seed. Confirm one winner and 45 units left after settlement. Disable the locked reviewer and reject fallback. |
| `child-cooldown` | Simulate a twelve-second bucket suspension. Verify the remaining delay, progress by another account and a shared attempt limit at simultaneous wake. |
| `delegation-paths` | Use real API sessions on two direct Rust routes. Inspect the destination, instructions, tool schemas and source disclosure. Deny one read and permit another. Additional backend paths have separate versioned tests as their adapters land. |
| `child-branch` | Refuse a remote target and a cycle. Cancel a branch at a pending decision and reconcile an unknown upload without replay. |
| `child-image` | Generate one image, edit a normalized source with a selected mask, verify request bodies, charges and child-only artifact access. |
| `child-collision` | Run two writers on one file revision, a volatile question and a separately limited route. Require one edit, no duplicate upload and no parent transcript change. |
| `children-share` | Run parent, two children, two queued assignments and image intake against the shared process limit. |
| `child-pressure` | Stress the real in-process scheduler with 100 queued tasks. Inspect request bytes, completed receipts, peak active count, elapsed time and independent process memory. |

The [long-history comparison](../examples/long-chat.md) runs the child and media work at three actual history sizes. For additional terminal, authority and feature checks use the following commands after the locked dependency setup.

```sh
cargo test -p antigem-agents --all-features --offline --locked
cargo test -p antigem-agents --no-default-features --offline --locked
cargo build -p antigem-cli --offline --locked
python3 -B sim/agents_terminal.py
python3 -B sim/agents_credentials.py
python3 -B sim/agents_interruption.py
python3 -B sim/media_terminal.py
python3 -B sim/agents_services.py
cargo build -p antigem-cli --features rhai --offline --locked
python3 -B sim/agents_services.py --rhai
```

The interruption harness kills the owner after a local peer receives the upload. It verifies the tree lock, rejects a resend, simulates a storage failure during reconciliation and checks the recovered child history. The credential harness checks alternating accounts and fragmented credential echoes at the private storage and export boundaries. The media harness tests both sides of an aggregate budget limit. The service tests use a separate temporary checkout with a synthetic Git marker. They exercise root isolation, read revisions, an intervening edit, workflow approvals and a separately scoped MCP session. No Git commands, vendor integrations, commercial endpoints or actual device links are exercised.

## P13 editor checks

Use the [Linux server](acp-agent.md). `cargo sim phase P13` exercises the actual engine, store, policy and ACP stream. Run one row with `cargo sim case acp-files --seed 37` or substitute another full ID. The editor peer fragments incoming UTF-8, correlates independent callback IDs, caps retained updates and checks that tracked reservations return to baseline.

| Cases | Assertions |
| --- | --- |
| acp-standard, acp-replay, acp-concurrent | Standard-only editor, unsupported extensions and setup errors, slow cancelled load, complete reload, listing cursors, independent mode and model switches, late permission |
| acp-refusal, acp-files, acp-stale, acp-restricted, acp-write-lost | Disk and buffer separation, explicit scope, deny and use-limit rules, symlink, filtering, changed document, missing write acknowledgement |
| acp-cancel, acp-auth, acp-expiry, acp-lost | Fragmented stream, credential file checks, virtual-time expiry, lost upload response and exclusive local recovery |
| acp-interactive, acp-terminal-stop, acp-images | Form, plan, program allowlist, terminal cancellation and cleanup, vision and output replay |
| acp-extensions, acp-control, acp-mcp, acp-stdio | Negotiated controls, volatile tickets, child idempotency, selected HTTP and digest-pinned helper grants |

The separate workspace keeps the SDK's JSON ordering features out of the engine. After caching its locked dependencies run these commands in order. It needs Rust 1.88 or newer.

```sh
cargo test -p antigem-acp --all-features --locked --offline
cargo build -p antigem-cli --features acp-agent --locked --offline
CARGO_TARGET_DIR="$PWD/target/acp-compat" cargo build --manifest-path sim/acp-compat/Cargo.toml --locked --offline
env -i target/acp-compat/debug/antigem-acp-compat debug
```

After the debug ACP build, `python3 -B sim/acp_terminal.py` checks the example settings, v1 response to a higher offer, disabled metadata extensions, active lock denial, a dropped HTTP reply, private export, stale and duplicate resolution, and a different editor identity. It expects exactly one loopback upload.

## P14 embedded host

The [host contract and audit](embedded.md) distinguish Rust evidence from app and device requirements. All eight host cases run through `cargo sim phase P14`. Use `cargo sim case embedded-rotation --seed 37` to repeat one case.

| Cases | Exercise |
| --- | --- |
| embedded-rotation, embedded-retry | Identity fallback, duplicate queue delivery, fresh viewer, reoffered batch, pinned vault, restored 7 s countdown, one extension, retry suppression |
| embedded-grants, embedded-interrupt | Stale document revision, URI revocation after approval, successful in-process callback, forged route, bytewise stream, one slow warning, background cancellation, late response |
| embedded-death, embedded-exit | Unsent recovery, exclusive generation fence, abrupt helper exit after upload, no blind replay, read-only history during review |
| embedded-pressure, embedded-side | Memory save, skill inspection, thumbnail and range isolation, process budget exhaustion, 100 viewer rotations, volatile side request on loopback during a pending main request and cancellation on detach |

## P15 outbound ACP

Run `cargo sim phase P15` on Linux. Each subprocess is an instance of the digest-pinned simulator in a temporary directory. No installed agent, account or registry network request is used. See the [client ledger](acp-client-v1.md).

| Fixture | Expected boundary |
| --- | --- |
| picker-discovery | Metadata only, disabled profile, altered digest, unsafe environment and stale launch confirmation |
| picker-adapter | Synthetic adapter with agent-managed login, model and Boolean controls, grant selection, history, duplicate callback refusal and cross-account denial |
| picker-isolation | Minimal peer continues after an incompatible version and a separate agent exit. A late chunk shares a write with the terminal reply. |
| picker-cancel | Prompt cancellation during a permission request answers cancelled and excludes late content |
| picker-services | Exact line disclosure, refusal, symlink and unlisted path checks, unsupported write, form and declined URL |
| picker-child | Coordinator child prompt, approval routing, denied peer action, billing limit refusal and one upload |
| picker-loss | Absent MCP capability and oversized response, readable review state, stale cursor and no resend |

For a separate pseudo-terminal check, build the simulator, then the CLI with both roles. This uses one local command against the Rust agent and two independent synthetic peer paths.

```sh
cargo build -p antigem-sim --locked --offline
cargo build -p antigem-cli --features acp-agent,acp-client --locked --offline
python3 -B sim/picker_terminal.py
```

Run the feature-enabled CLI build immediately before the terminal test. A later default-feature workspace test can replace the executable with a build that has neither ACP entry point.

## P16 native contracts

`cargo sim phase P16` exercises the [native host contract](native-adapters.md). The five-family fixtures rotate their starting family with the seed. Each test uses a private SQLite tree, real scheduling and a scripted Rust service. The alternative executor counts and rejects any unexpected fallback. The parent request count comes from the coordinator's main usage category.

| Fixture | Evidence |
| --- | --- |
| native-sessions | Each family starts one focused task, rekeys, deduplicates, records provider-managed activity, releases and reattaches. The operator approves one eligible action and refuses another. An ungranted action cannot reach the operator. |
| native-interrupt | Each family confirms stop at an approval boundary. A late allow fails. |
| native-reattach | Missing resume support leaves the task in review for every family. |
| native-loss | Wrong account, stale generation, missing send acknowledgement, read-only recovery and unconfirmed interruption. |
| native-queues | Teams and Jarvis isolation, second-tree rejection, duplicate receipt recovery, target withdrawal and durable ID history on reopen. |
| native-contention | Two simultaneous writers per family compete for the same path. A barrier keeps the winning simulated effect open until the other decision. Only one write authorization succeeds. No real workspace is edited. |

## P17 Agent MCP

Run `cargo sim phase P17` to exercise two isolated callers, conflicting and repeated IDs, revocation, bounded wait cancellation, a shared budget race, dropped replies and parity against the direct native fixture. The only services are scripted. Seed parity reverses the initial polling order in the budget case.

```sh
cargo test --locked --offline -p antigem-sim --test agent_mcp
cargo build --locked --offline -p antigem-cli --features agent-mcp
python3 -B sim/agent_mcp_terminal.py
```

The integration test uses the existing Rust MCP client's discovery, catalog, review and invocation code with both protocol versions over a byte relay. The terminal check uses separate owner and connector processes, an independent JSON-RPC caller and one synthetic model request on numeric loopback. It also verifies role isolation, transport revocation, retained direct access and a new owner process reading the original receipt without another request.

## P18 portable conversations

Run `cargo sim case handoff-round-trip --seed 37` or `cargo sim phase P18`. The [operator guide](portable.md) describes the trusted inputs. Seed rotation changes the order of the three quota scenarios. A scripted billing observation never changes the actual context allowance.

| Case | Check |
| --- | --- |
| handoff-round-trip | Codex confirmed through 18, rejected send, reviewed Claude Code handoff, protected omissions and original queue. Return only 19–22, decline after native loss or reopen with the receipt missing. |
| handoff-modes | Edited selection, summary-only compression, holes below each destination's cursor, Smart, full, fresh boundary and retired ID. |
| handoff-policy | Model update and reuse, stale writer, foreign account, effect uncertainty, changed tools, queue and token limits. |
| handoff-privacy | Protected and mixed turns, forbidden edits, canaries, history revocation after preview, partial response, changed receipt and purge. |
| handoff-acp | Launch the P15 controlled ACP process and send a reviewed v1 text block through the real client. Verify return through the separate native peer. |
| handoff-long | Synthetic 100,000-turn SQLite fixture. Page a window, refuse full overflow, choose the recent tail and select two endpoints with a precise omission range. |

The store test interrupts settlement after local messages and delivery index rows have been added. It checks atomic rollback and successful confirmation once. After building the debug CLI, `python3 -B sim/thread_terminal.py` checks the operator commands across processes, including retention, decline protection and replay refusal.

Use `python3 -B sim/thread_stress.py` with the debug binary for an additional race check. Three seeded schedules each propose 64 changes across four synthetic sessions. Two independent CLI processes compete to emit each approved envelope. A Python model checks the disclosed set, original ownership, fresh boundary and last confirmed position without consulting the Rust selector.

For bounded transfer profiling run `python3 -B sim/thread_scale.py`. It creates a private synthetic store, prepares 1K, 100K and 1M turns and records three Smart previews per size with the same allowance. It reports CLI wall time and child wait4 peak RSS. Results include startup and may reflect the launcher. This diagnostic is separate from B11's settled memory comparison.

## P19 host operations

`cargo sim phase P19` uses synthetic verified identities, independent private stores, typed Rust service payloads and the normal engine and workspace policy. It does not start the Go bridge or a live link. Read the [host contract](hosts.md) before interpreting the results.

| Case | Exercise |
| --- | --- |
| host-matrix | Nine execution types with and without project access. Wrong owners, denied camera, expired frame, replaced credential, stale pin or channel and unbound actor. |
| host-loss | Independently approved Linux patch on a disposable desktop project. Lose the reply, reconnect and inspect. Check a same-named phone file, duplicate, changed payload and replaced trust revision. |
| host-revoke | Interrupt a prepared request, issued work or work already committed. Exercise expiration and persistent disable. Seed order rotates these boundaries. |
| host-headless | One-use policy on a server. Reject substituted content, expired credential, unsolicited viewer and protected result. Stop only the accepted Rust prompt. |
| host-decision | Require a live decision on the caller's own turn. Check the host, foreground, digest and late answer. |
| host-stream | Stall 16 readers, fill ordinary memory and cancel a job. Reorder and repeat events, interrupt rendering, lose an acknowledgement and reconnect at a seed-selected page. Check split secret exclusion and revocation. |
| host-migrate | Three installations with the same local session ID. Stale approval, lost owner, explicit receipt recovery, separate histories and rollback to standalone. |
| host-crash | Four isolated helpers exit after preparation, issuance, fixture effect or receipt. Reconcile the two unknown outcomes from independent evidence. No external program is executed. |
| host-ownership | Exclude simultaneous portable and linked operations. Refuse an inaccessible root, stale profile or second service owner. |

`cargo test --locked --offline -p antigem-store --test hosts` exercises durable acceptance, reconnect, history and revocation for all 18 contract combinations. `python3 -B sim/hosts_terminal.py` checks local controls with the debug CLI. Virtual host labels establish no evidence about actual OS grants, native process isolation, hardware or network transport.

## P20 repeatable target review

Read [the Linux review and reproduction sequence](release.md) for the independent package, socket, minimum-toolchain, history and cost checks. The normal release selector needs the locked Rust workspace and its prepared inputs. It never fetches a provider model, consults an account or publishes a package.

The [reviewed inventory](../sim/release-scope.json) freezes every phase by count, stress count and SHA-256 of the ordered case array with recursively sorted object keys, compact separators and UTF-8 encoding. The source fingerprint covers the sorted workspace-relative input paths listed by [the simulator build](../sim/build.rs). For each path hash its UTF-8 bytes, one NUL byte and the raw 32-byte SHA-256 of its contents into the aggregate SHA-256. A new case, changed expectation or reordered fixture needs a reviewed inventory change. Updating evidence documents alone leaves the build fingerprint intact.

| Case | Evidence |
| --- | --- |
| release-coverage | Catalog and gateway dispositions, built-in model metadata, pinned protocol versions and attribution. No live status. |
| release-transcript | Group split text before filtering. Interrupt output, omit raw activity, stream 10K imported notes and check the closing entry count. |
| release-rollback | Recreate a disposable previous-version fixture, interrupt an upgrade, verify rollback, repeat successfully and reopen after a partial upload with a queued command. |
| release-evidence | Validate all 34 identifiers and the pinned fixture set. Alter selected fields in an actual local result and require rejection, including a changed revision, missing result, external attempt or real charge. |

`cargo sim release` replaces stale pass markers before work starts. It runs all non-stress scenarios, then the stress-only set. Check both the exit code and `target/sim/release-summary.json`. The raw `target/sim/release.json` includes exact case records. Spend counters in the harness describe synthetic inputs. The separate network witness observes the release process tree. Its instrumentation changes timings, so repeat the ordinary untraced release for memory and performance comparisons.

For a new milestone, preserve the previous evidence, review the target and fixture changes, rebuild both CLI and simulator, then regenerate a separate local record. The [acceptance map](releases/acceptance.md) explains how the offline results differ from external confirmation.
