# Decision sheet

[Overview](README.md) · [Roadmap](ROADMAP.md) · [First coding task](docs/13-coding.md)

**P00 design baseline · 27 December 2026.** The owner confirmed the first host, platform scope, service split, first provider format, storage owner and permission defaults. D06 records the previously selected license. These decisions guide the implementation. They do not authorize installation, provider spend or public distribution.

## Direction from the discussion

- Build the Rust agent as a useful product in its own right. Preserve later embedded AntiGem use.
- Support our agent in both ACP directions. Preserve native integrations for existing agents. Support cross-agent delegation through MCP as well as efficient internal calls.
- Distinguish choosing a new primary agent, selecting a subagent and asking a transient side question.
- Give the user meaningful control of prompt content, tools, model selection, providers, data disclosure, memory, hooks, skills, plugins and inspection.
- Minimize process launches and cache churn. Keep low-memory Android devices in scope. Measure actual cost.
- Build the [offline test suite](docs/14-offline-testing.md) starting in P01. Keep required automated checks independent of API tokens, installed vendor CLIs and internet access. Separate measured live compatibility from simulated behavior.

## Accepted P00 decisions

| ID | Owner's choice | Implementation consequence |
| --- | --- | --- |
| D01a · First host | Desktop CLI first | P01 starts with deterministic in-memory replay. Keep the public contracts portable. Measure Android feasibility early at P04. |
| D01b · Coverage | All proposed modes, delivered in stages | Support Android ARM32 and ARM64 directly, the separate Android x86_64 build, Termux, chroot, Windows, macOS, Linux, linked PCs and headless servers. See the [host matrix](docs/11-integration.md#execution-ownership). |
| D02 · Responsibilities | Rust engine, Kotlin app services and existing Go bridge | Rust owns API turns, context, policy, provider codecs and API children. Kotlin owns app UI and device services. Go owns managed external processes and linked-host access. No bridge required for direct API chat. |
| D03 · First API | OpenAI-compatible Chat Completions | Exercise streaming and non-stream replies against a scripted peer in P02. A configurable URL and model ID allow other compatible endpoints. Responses, Messages and Gemini keep their own later codecs. |
| D04 · Storage | Rust owns SQLite on every execution host | The Rust store owns schema, migrations, transactions, paging and recovery for Rust sessions. Kotlin consumes typed pages and events. Go transports approved operations. Existing native sessions and app drafts keep their current owners. |
| D05 · New coding profile | Allow approved project reads. Ask before edits, commands and external transfers. | Keep protected paths inaccessible. Require explicit approval for outbound content and destination, independent of local read permission. Never infer consent from a selected model or an active device link. |
| D06 · Distribution | [GPL-3.0-or-later](#project-license) | Retain third-party notices and apply the same SPDX expression in P01 package metadata. |
| D07 · Long-chat RAM | Balanced defaults, advanced user control and no history-driven growth into hundreds of megabytes | Use [one shared memory budget](docs/16-memory-budget.md) across chats, tools and children. Proposed 64 MiB tracked limit and 128 MiB standalone peak target need [measured evidence](examples/long-chat.md). |

## Implementation boundaries

The following are engineering choices for the first milestone. A later implementation can change an adapter without reopening the owner's decisions above.

| Area | Decision and reason | Revisit when |
| --- | --- | --- |
| Identity and event order | Use opaque thread, session, turn, run, call and attempt IDs. Pin the execution host, workspace, provider account and profile revision. Deduplicate a command by caller and request ID. A new owner generation fences stale actions. | P01 exercises duplicate and late events. P18 adds delivery positions across native sessions. |
| Request and transport | Rust owns the immutable request plan, retry count, deadlines and final result. P01 uses an in-memory port. P02 uses the same port for a native HTTP transport and a test peer. Start with bearer-key auth by host handle, plus explicitly configured unauthenticated endpoints. | Compare Kotlin-backed Android transport against portable Rust at P04. Never let both layers retry independently. |
| Secrets | The execution host's credential store holds credentials. Expose only a scoped handle to the engine. Bind injection to destination, account and purpose at dispatch. Tests use an isolated fake vault. No key in SQLite, prompts or traces. | Before adding managed cloud sign-in, uploads or network hooks, define the new binding and failure behavior. |
| Storage | Keep P01's store in memory. Add effect journaling before real writes and a private Rust-managed SQLite database by P04. Use short transactions, a single migration owner and bounded artifact references. | Choose SQLite linkage, WAL settings, backup handling and memory caps using crash and size evidence. Never share a live database across devices. |
| Tools and approval | The CLI or Kotlin UI collects the decision. Rust checks permissions and final arguments. The workspace owner revalidates the grant and file revision before applying an edit. Keep the shell unavailable until P06 supervision exists. | A host unable to enforce a required restriction must refuse that operation. Review opaque processes and external grants per host. |
| Cross-host work | The existing Go bridge authenticates the peer, checks the named operation and routes it to the selected execution authority. The host's Rust session owns its own requests and storage. Never replay a failed remote edit locally. | P19 adds authorized service operations. A connection by itself grants nothing. |
| Event schema | Start with the [version 1 envelope](examples/first-turn.md#shared-identity-and-command-shape), bounded UTF-8 JSON messages and separate artifact handles. Reject unknown effectful commands and incompatible versions. Unknown optional display data may be skipped. | Freeze compatible events at P04. Keep the external protocol version independent from the internal schema. |
| ACP and MCP | Use ACP v1 as the initial interoperability target, v2 as a separate opt-in path. Implement MCP 2026-07-28 and legacy 2025-11-25 as distinct negotiated paths. Reuse native AntiGem integrations directly. | Pin schemas and fixtures as P09, P13 and P15 start. Select the managed ACP client implementation inside the existing Go-owned process lifecycle. |
| Dependencies and tools | Start P01 with stable Rust, edition 2024 and a provisional Rust 1.85.0 minimum for the small core, following the [edition baseline](https://doc.rust-lang.org/edition-guide/rust-2024/index.html). Use the app’s [API 24 floor](../antiGem/app/build.gradle.kts) and [NDK 27.1.12297006 reference](../antiGem/gradle/libs.versions.toml) for the first Android comparison. Keep optional modules outside the [minimal build](docs/12-acceptance.md#p00-baseline). | Check the lockfile and actual target builds before claiming minimum version support. Record any required floor change and affected hosts. |

**First task boundary.** The CLI accepts one user request, the engine selects a scripted route and requests an allowed read, then the user approves one revision-bound patch. A new disclosure asks for consent before sending data. P01 replays the sequence without real effects. P02 adds the wire format, P03 the disposable workspace and P04 persistence and restart. [The fixture](examples/first-turn.md) names each expected effect.

## Project license

**D06 · Accepted, 27 December 2026.** The owner selected GPLv3 to match the [AntiGem app](../antiGem/README.md#license). Use [GPL-3.0-or-later](https://spdx.org/licenses/GPL-3.0-or-later.html) for original project material, including the planned engine and CLI. The [license text](LICENSE), [grant](README.md#license) and [contribution terms](CONTRIBUTING.md) apply now.

P01 will declare `license = "GPL-3.0-or-later"` for the workspace packages, including any package inheriting workspace metadata. P20 reviews the distribution’s corresponding source, notices and dependency terms. Retain the separate [Models.dev notice](research/models-dev-LICENSE.txt).

## Later decision gates

| Gate | Candidate default and fallback |
| --- | --- |
| P04 • networking | Compare a single portable Rust HTTP stack with embedded Android OkHttp reuse plus native CLI transport. Choose by app bytes, memory, cancellation correctness, streamed throughput and connection reuse. Keep secret injection in the host boundary. |
| P04 • ABI | Compare a narrow explicit C/JNI interface with generated bindings on the same event corpus. Favor the smallest reliable option with clear buffer ownership. No public ABI promise before measurements. |
| P05 • catalogs | Versioned normalized index and optional provider shards. Keep hand-entered models functional offline. Pin stable inputs and review experimental feed changes. |
| P07 • images | Use client-controlled operations when per-call approval matters. Permit hosted image generation only after upfront cost and data authorization. |
| P08 • learning | [Implemented for standalone sessions](docs/context-cli.md). Retain host opt-outs when an app memory backend is linked. |
| P09 • caching | Direct frequent tools plus deferred search where supported. Use portable bounded search elsewhere. Offer eager schemas for small or unreliable tool-search models. |
| P10 • workflows | Evaluate Rhai against explicit structured workflows. Keep Native available everywhere and turn on Hybrid for measured profiles. |
| P11 • extensions | Portable data and reviewed translations first. Postpone foreign executable runtimes until isolation and lifecycle are acceptable. |
| P12 • coordination | Small in-process API children behind a host-independent contract. Maintain a separate coordinator entry point for callers without a Rust model. |
| P13 / P15 • ACP | Standard v1 interoperability before negotiated extras. Standalone Rust client optional. Compare a shared Rust client library against a Go-managed ACP adapter for app hosts. Pick one owner per binding. |
| P14 / P19 • app and hosts | Apply the agreed platform matrix to the live app and check availability, authorization and evidence per target. Reopen scope only if a concrete conflict arises. Preserve a phone path without bridge or Linux dependencies. |
| P18 • automatic switching | Default off. Require a reviewed handoff, explicit target and reconciliation of pending effects. |
| P20 • performance | Evaluate the smallest useful build and each optional increment. Publish measured ranges and limitations, including any missed goals. |

## Avoid expensive commitments too early

Do not start with a full agent marketplace, a universal daemon, one SDK per provider, a JavaScript runtime, a language parser per ecosystem, an embedding model, a background model router or an entire second app UI. Give each optional capability a port and a measurable trigger for adoption. A lightweight client can still invoke resource-intensive external agents. Report that cost to the user.

P01 can proceed from the approved baseline when requested. Keep later choices behind the named interfaces. Reopen a decision only when requirements or evidence change, recording the reason, compatibility impact and rollback.

## Implementation notes

- **P01** — v1 events use Unix milliseconds for display time and an authority-local sequence for order. One coalesced wakeup notifies the current viewer to page from a cursor. The memory store returns explicitly volatile receipts.
- **P02** — Use Hyper HTTP/1 with a single idle slot per native client, Tokio and Rustls behind the network feature. Keep the wire parser, plans and retry decisions independent of sockets. The CLI holds a prompted bearer in memory for one session. The first route has no automatic guarantee after upload. Only a trusted adapter can supply stronger receipt semantics. Revisit transport selection at the P04 measurement gate.
- **P03** — The first native adapter targets Linux with descriptor-relative openat2 and rename exchange on one filesystem. Require an explicit, separate private journal for writes. Preserve the executable bit and refuse unsupported metadata. A read-only session needs no journal. Keep other host implementations behind the same tool review and permit contracts.
- **P04 storage** — Use a private, Rust-owned SQLite database with bundled SQLite, versioned transactional migration, FULL synchronization and WAL on the execution host. Keep one serialized connection per opened database and share its handle. Files hold large immutable bodies. Host policy manages cache, range and spool limits. Do not open the live database across a device link. The Linux adapter uses a session lock during external effects and generation checks on storage commits.
- **P04 wire** — Freeze the [v1 JSON envelope](docs/wire-v1.md), including millisecond timestamps, cursor semantics, handle separation and existing command names. Prototype the [host transport](providers/src/host.rs) alongside native HTTP. Leave the app ABI and choice of Android transport open for real app measurements.
- **P05** — Keep profiles independent from the catalog. Use an explicit, digest-verified local snapshot import and retain the prior pointer for rollback. A route, profile, account, credential revision or model change invalidates the corresponding continuation. Keep signed provider material in volatile memory. Retain detailed inspector records only under a separate host quota. In the native transport, classify any lost response after upload as uncertain unless a future adapter can supply a stronger receipt guarantee.
- **P06** — Keep the policy engine data-only and separate its authenticated principal from proposed arguments. On Linux, supervise digest-pinned ELF jobs with process groups, pidfds and bounded output. Native-only builds can omit jobs. An explicitly trusted process is outside the mediated filesystem and egress guarantees. Keep external hooks, PTY, shell syntax and separate network tools unavailable until a host implements and grants them.
- **P07 media** — Compile image support as an optional Rust client feature. Use a separate image profile, scoped picker, normalized PNG artifacts, one preview-bound decision per action and a session-owned media ledger. The app can supply its own picker and decoder. Preserve the original operation ID and provider job on interruption. Only a reviewed status request can continue an asynchronous job. Record configured prices independently of provider-reported billing.
- **P08 context** — Use a local scope-keyed topic index and opt-in bounded context. Keep automatic learning and paid helper requests off by default. Use a conservative history cutoff after memory invalidation to avoid automatic reuse of an old claim. Keep the original transcript under separate retention. A fresh stateless side request uses the process budget and has no store or tool executor. The terminal can promote a reviewed selection through an ordinary queued command. No application migration or remote synchronization is enabled.

- **P09 MCP** — Keep connection approval separate from each operation. Use a private connection per authority with an in-memory catalog and explicit grants. Newer notifications invalidate old handles before a replacement snapshot can be published. Default to the portable search schema when choosing deferred discovery. Responses client search and Messages cache markers are explicit route flags. Support pinned 2026-07-28 and 2025-11-25 wire paths, pre-registered OAuth public clients and independently supplied credentials. The optional Linux stdio adapter shares executable verification with supervised jobs. No unreviewed process launch or provider-side discovery.
- **P10 workflows** — Default to Native. Offer structured plans separately from the pinned, optional Rhai 1.28.0 interpreter. Use a checked syntax subset, isolated bounded workers and the same host permission gates for each operation. Retain one durable key per workflow and record individual step results. An interruption cannot authorize restarting the program. Fixed offline programs do not justify changing a model's default mode.
- **P11 packages** — Support data-only translation through an optional package reader and a private, scope-bound SQLite revision store. Cache immutable files in verified chunks and update selected components atomically. Invalidate prior permissions and handles on trust changes. Require explicit interactive approval for remote resolution and a separate grant for each integration. Foreign commands remain data. A role needs an owner-defined route before delegation.
- **P12 coordination** — A scoped Rust coordinator owns an exclusive task tree in the private host store. A single transaction records each admission with its idempotency receipt and financial hold. Default to a task-only assignment and two active child slots within the process policy. Issue separate client capabilities to model sessions. Keep approval and account selection private to the owner. Host policy and service definitions are part of the admitted identity. Supported Linux children use their own engine, context and workspace gates. Optional worktrees are explicitly mounted pre-existing checkouts. Keep external peer control behind the executor interface.
- **P13 ACP agent** — Pin v1 schema 1.26.1 and exercise the Linux stdio entry point against independent SDK 5.10.0. Use a separate test workspace to isolate JSON ordering features. Scope an editor by configured identity, host and workspace. Bind settings to a fingerprint, share use counters across sessions, and hold a slot through replay. Client services and extensions require both host permission and peer support. Keep uncertain delivery in the original journal and expose resolution only to the local owner. See the [role ledger](docs/acp-agent-v1.md).
- **P14 standalone** — Keep the service owner separate from the attached viewer. Use the existing store, batched v1 event stream, typed host grants and host HTTP exchange. Recover only known unsent input. A stop while uploaded or executing preserves uncertainty. Compile optional media, skill inspection and native side transport independently. The measured Rust dylib has no stable ABI commitment. Defer JNI, platform transport, managed UI and hardware decisions to the app integration. See the [host audit](docs/embedded.md).
