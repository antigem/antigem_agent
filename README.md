# AntiGem Agent

**[Current progress and next step](progress.md)** · [Phase checklists](ROADMAP.md) · [Evidence](evidence.md) · [AI handoff instructions](AGENTS.md) · [GPL-3.0-or-later](#license)

Start with the [standalone user guide](docs/user-guide.md) for the implemented Rust CLI. The [Linux review](docs/release.md) separates offline results from the remaining app, device and provider checks. The design chapters also describe planned features.

## Build and replay

The main workspace requires Rust 1.85 or newer and a native C toolchain. The independent ACP SDK harness requires Rust 1.88 or newer. See the [review](docs/release.md) for the tested toolchains and feature sets.

```sh
cargo fetch --locked
cargo build --release --locked --offline
target/release/antigem --version
target/release/antigem replay < examples/replay.json
cargo test --workspace --locked --offline
cargo sim release
```

Replay accepts one bounded JSON recording on stdin and emits JSON events, one per line. Add `"stop_after": 1` at the top level to stop after the first frame. The replay command cannot contact a provider or execute a tool. Events include the supplied text. Use synthetic recordings only.

The complete [offline suite](docs/14-offline-testing.md) targets Linux x86_64. It requires no API tokens or vendor tools. `cargo sim list` shows implemented scenarios. The default CLI build excludes the simulator.

See the [CLI guide](docs/cli.md) and [host controls](docs/hosts.md) for profiles, authorized chat, Linux project edits, session recovery and memory settings. The [v1 envelope](docs/wire-v1.md) describes the portable host boundary. The optimized release suite includes a multi-minute long-history comparison. Use `cargo sim quick` for the short loop.

## Build the agent first

Start by proving one complete coding task. A user chooses a provider, opens a project, previews a request, watches a file read, approves a small patch, interrupts the next operation and reopens the chat. The transcript should explain what was sent, what ran, what changed and what still needs a decision. Do this with a tiny CLI and replayable transport. Measure the Android boundary early, before adding the large catalogs and optional runtimes.

The same core should handle an Android chat on a 32-bit phone with no Linux environment, a desktop terminal session, or an agent started over ACP. The host determines available operations. Existing AntiGem integrations remain independent. A user can eventually ask Claude Code to delegate to Codex even when no Rust model session exists.

The [accepted design](DECISIONS.md#accepted-p00-decisions) covers all planned hosts, OpenAI-compatible Chat Completions first and Rust-owned SQLite. The default Coding profile permits ordinary reads inside approved project roots and asks before edits, commands and external transfers.

The [first coding turn](examples/first-turn.md) describes the target for the first milestone. The [rollout plan](ROADMAP.md) separates future capabilities from current implementation. See [measurements and remaining gaps](docs/releases/acceptance.md) for the reviewed scope.

## Reading map

| Need | Design |
| --- | --- |
| Where the code runs, proposed crates, turn and storage model | [01 · Core and host contracts](docs/01-core.md) |
| Remove every prompt addition, inspect and customize requests | [02 · Profiles, prompts and inspector](docs/02-control.md) |
| Cover OpenCode’s catalog, custom gateways, streams and usage | [Provider guide](docs/provider-guide.md) · [03 · Providers](docs/03-providers.md) · [338-ID planning ledger](research/providers.md) |
| Change MCP servers in an active conversation | [MCP client](docs/mcp-client.md) · [04 · Live tools and cache reuse](docs/04-mcp-cache.md) |
| Built-ins, images, workflows and Rhai | [Image CLI](docs/media.md) · [Workflows](docs/workflows.md) · [05 · Tool runtime](docs/05-tools.md) |
| Block dangerous commands, redact secrets, configure hooks | [Linux policy guide](docs/policy-guide.md) · [06 · Permissions, hooks and privacy](docs/06-safety.md) |
| Model-written memory, context compaction and ephemeral side questions | [Context CLI](docs/context-cli.md) · [07 · Memory and /btw](docs/07-memory.md) |
| Choose every child model, delegate, switch and return | [Portable conversations](docs/portable.md) · [Child CLI](docs/delegation.md) · [Native contracts](docs/native-adapters.md) · [08 · Orchestration](docs/08-agents.md) |
| Paste a GitHub URL or install command, select plugin components | [Package CLI](docs/packages.md) · [09 · Skills and plugins](docs/09-extensions.md) |
| Expose ACP, consume ACP and delegate via MCP | [Linux ACP agent](docs/acp-agent.md) · [ACP picker](docs/acp-client.md) · [Agent MCP](docs/agent-mcp.md) · [10 · Interoperability](docs/10-protocols.md) |
| Connect to the Kotlin app, native agents and existing Go bridge | [Embedded Rust host](docs/embedded.md) · [11 · AntiGem integration](docs/11-integration.md) |
| Measure size, latency, battery, token use and failures | [12 · Performance and acceptance](docs/12-acceptance.md) |
| How to find relevant code, preserve unsaved work and review a diff | [13 · Coding workflow](docs/13-coding.md) |
| Test one phase or the whole agent without API keys | [14 · Offline testing](docs/14-offline-testing.md) · [Scenario recipes](examples/offline-scenarios.md) |
| Configure retries, delays, slow responses and interrupted streams | [15 · API timeouts and retries](docs/15-api-recovery.md) |
| Keep long chats responsive and adjust RAM, cache and storage limits | [16 · Memory budget](docs/16-memory-budget.md) · [Long-chat test plan](examples/long-chat.md) |
| Walk through exact settings and outcomes | [Worked examples](examples/walkthroughs.md) |
| Compare T3 Code, OpenCode, Claude Code, Codex, Goose, Pi, Aider and Cline | [Research notes and pinned sources](research/reference-agents.md) |

## One model turn, several entry points

```mermaid
flowchart TD
    CLI[Standalone CLI] --> Engine[Rust turn engine]
    App[AntiGem chat backend] -->|embedded host| Engine
    Editor[External editor] --> ACP[ACP agent adapter]
    ACP --> Engine
    Engine --> Build[Context and request builder]
    Build --> Transport[Provider codec and host transport]
    Engine --> Policy[Permission and data checks]
    Policy --> Tools[Built-in tools and MCP clients]
    Policy --> Delegate[Delegation interface]
    Delegate --> Coordinator[Shared coordinator]
    Others[Other agents via Agent MCP] --> Coordinator
    Picker[App agent picker] --> Coordinator
    Coordinator --> RustChild[Rust API sessions]
    Coordinator --> Native[Existing native integrations]
    Coordinator --> Client[ACP client for additional agents]
```

Direct calls, MCP and ACP enter the same authorization and accounting paths for the operations AntiGem controls. An external executable may have access outside those paths. Label that trust boundary before launch.

## Design commitments

1. A plain API chat needs no shell, sidecar, plugin scan, model-generated title, vector database or background summarizer. Add work only for enabled features. Measure both idle cost and total cost to finish the task.
2. The user can replace or omit AntiGem's instructions and select the exact tools and content sent. Enforce access outside the prompt. Never claim visibility into hidden provider instructions.
3. One authority owns each active turn, each tool side effect and each queue item. A connection failure cannot authorize a retry, an account switch or execution on a different device.
4. Keep large data out of prompts, UI events and idle memory. Review each outbound destination. Let a user erase history and see the limits of local deletion.
5. Integrate existing agents through their current paths. Use ACP for additional agents and external editors. Use MCP so other agents can reach the same delegated operations under their own grants.

## License

AntiGem Agent is free software. You may redistribute and modify it under the [GNU General Public License](LICENSE) as published by the Free Software Foundation, either version 3 of the License, or (at your option) any later version. It is distributed without warranty. See [LICENSE](LICENSE) for the full terms.

SPDX-License-Identifier: GPL-3.0-or-later

This applies to the original work in this repository, including the planning documents. Third-party material retains its own terms, including the [Models.dev notice](research/models-dev-LICENSE.txt). See [contributing](CONTRIBUTING.md) for contribution and attribution requirements.
