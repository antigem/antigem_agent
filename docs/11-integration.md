# 11 · Integrating with AntiGem

[Overview](../README.md) · [Core](01-core.md) · [Protocols](10-protocols.md)

Source map reviewed 27 December 2026. Local links assume sibling directories `antiGem` and `antigem_agent`. Reopen the live implementation before coding. The original [agent discussion](../../antiGem/docs/antigem_agent/README.md), [ACP proposal](../../antiGem/docs/acp_docs/README.md), [multiplatform roadmap](../../antiGem/docs/multiplatform_guide/README.md) and [Device Link architecture](../../antiGem/docs/device_link_guide/ARCHITECTURE.md) remain app planning references. No app changes are part of this repository’s planning pass.

## Execution ownership

The [standalone Rust operation boundary](hosts.md) enforces the ownership rules in isolated tests. The current Go registry still needs explicit handlers for real linked use.

The owner selected all modes in [P00](../DECISIONS.md#accepted-p00-decisions), beginning with the standalone desktop CLI. The table describes rollout targets. Each Rust API session has one execution host responsible for the model loop, scoped context, SQLite, budget and local effect journal. A delegated operation can run elsewhere only with an explicit host binding and data grant.

| Viewing client and execution mode | Engine location | Available by design | Must remain conditional |
| --- | --- | --- | --- |
| Desktop CLI on Windows, macOS and Linux | Rust in its own process | Replay first, then direct APIs, granted workspace, native tools and Rust SQLite | Shell, sandbox, cloud auth, external agents, provider and plugin runtimes |
| Android ARM32 and ARM64 direct | Embedded Rust loaded on demand | Direct API chat, approved Android file access, in-process services, local persistence | No implied local Linux, Go bridge, PTY or external CLI. Honor content URI and background restrictions. |
| Separate Android x86_64 distribution | Same contracts with matching ABI | Direct features after packaging and evidence | Avoid adding x86 dependencies to the ordinary ARM artifact. |
| Android with Termux | Embedded Rust owns a direct chat. Go runs approved external tools in the Termux environment. | Runtime-specific path grants and processes | A separate full Rust session in Termux needs an explicit binding and its own Rust store. |
| Android with Linux chroot | Same direct chat option, with Go managing approved processes inside the selected root | Chroot-local paths and available tools | No path or credential inheritance from Android or Termux. A whole-agent chroot session owns its store inside that host. |
| Standalone desktop app | Local Rust engine exposed to shared Kotlin, with Go for managed external processes | Same typed session, storage and events | Select in-process loading or managed local IPC at packaging without changing ownership. |
| Phone or desktop connected to PC | PC runs Rust and owns its project, store and effects. Existing Go bridge authorizes and routes Device Link operations. | Separately authorized remote sessions and commands | Pairing never grants workspace or agent access. Never fall back to the viewing device after a failed save. |
| Headless server | Server-side Rust with the existing Go bridge, no Kotlin UI dependency | Configured provider, scoped project and supported agent operations | Operator policy controls noninteractive approvals. No phone callbacks unless explicitly granted and reachable. |

This is an intended matrix, not current availability. The app’s [packaging](../../antiGem/app/build.gradle.kts) sets API 24 and distinct ARM and x86_64 choices at the reviewed snapshot. See [Rust targets](https://doc.rust-lang.org/rustc/platform-support/android.html) and [Android page sizes](https://developer.android.com/guide/practices/page-sizes). Verify every linked native library, Android API floor and 16 KB compatibility during packaging. The local API engine should have no dependency on the arm64 Linux bundle.

## Connect to the existing app

| Existing code | Reuse and required changes |
| --- | --- |
| [AgentKind](../../antiGem/chat-models/src/main/java/ai/antigem/domain/model/AgentKind.kt) and [ChatViewModel](../../antiGem/app/src/main/java/ai/antigem/ui/chat/ChatViewModel.kt) | The agent kind currently owns a conversation. Add a distinct API agent identity with stable serialization. Audit exhaustive routing, default order, model pickers, profile restore, chat IDs, queue keys, archive, fork, search and retry. Preserve offline Local and all existing values. |
| [AgentChatBackend](../../antiGem/app/src/main/java/ai/antigem/data/agent/AgentChatBackend.kt) | Add a thin backend implementing send, stop, fork, foreground, running commands, queue interruption, history paging, trim, checkpoint and detail fetch. It projects Rust events into existing chat models. Never use formatted text to infer a status. |
| [ChatSessionStore](../../antiGem/app/src/main/java/ai/antigem/data/agent/ChatSessionStore.kt) and [queue](../../antiGem/app/src/main/java/ai/antigem/data/agent/queue/MessageQueueManager.kt) | Keep drafts and app queue in Kotlin. Transfer a stable submission ID to one Rust owner. Positive durable acceptance retires the queue row. Timeout is unconfirmed. Forward a terminal event once even when a screen reattaches. Keep Teams and Jarvis callbacks separate. |
| [BridgeEventCursor](../../antiGem/chat-engine/src/main/java/ai/antigem/domain/chat/BridgeEventCursor.kt) | Reuse replay concepts. Detect owner-generation changes and missing ranges, resnapshot, suppress duplicates and accept only events matched to this binding. |
| [InlineMediaStore](../../antiGem/chat-engine/src/main/java/ai/antigem/data/media/InlineMediaStore.kt) | Reuse cache and display paths for images. Keep the authoritative private artifact separately retained. Stream by handle. Avoid embedding full base64 in the UI timeline and JNI events. |
| [BoundSecrets](../../antiGem/app/src/main/java/ai/antigem/data/security/BoundSecrets.kt) | Add a separate owner-bound alias and binding containing profile, origin, purpose and account. Expose injection by handle. Treat a missing or locked key as unavailable. Keep API credentials separate from bridge and hub authorization. |
| [PromptExpansion](../../antiGem/app/src/main/java/ai/antigem/data/remote/PromptExpansion.kt) | Preserve user-entered text and expansion labels. Select exactly one expansion owner per source. Pass a structured marker so Rust cannot expand the same command twice. Intercept private side questions first. |
| [AgentMemory](../../antiGem/app/src/main/java/ai/antigem/data/memory/AgentMemory.kt), [MemorySync](../../antiGem/app/src/main/java/ai/antigem/data/memory/MemorySync.kt), [bridge memory](../../antiGem/agy_ide_bridge/pkg/memory/) | Support existing opt-outs, history setting, project scope, paging and conflict handling. Choose a single structured writer. No duplicate parsing of legacy memory blocks. An embedded phone can use a private backend with no bridge. |
| [AgentSkillsClient](../../antiGem/app/src/main/java/ai/antigem/data/skills/AgentSkillsClient.kt) and [agentskills.go](../../antiGem/agy_ide_bridge/pkg/plugins/agentskills.go) | Reuse repo, ref, path and plugin kind discovery. Extend inspection with schema and component-level results. Existing code recognizes several native layouts but a root plugin file needs disambiguation. No native CLI invocation on plain import. |
| [PluginRepositories](../../antiGem/app/src/main/java/ai/antigem/ui/browser/PluginRepositories.kt) and [ExtensionSkills](../../antiGem/app/src/main/java/ai/antigem/ui/browser/ExtensionSkills.kt) | Reuse proven listing UX, progress and provenance. Android browser extensions retain their own runtime, state and permissions. |
| [AndroidLocalBridgeServer](../../antiGem/app/src/main/java/ai/antigem/data/remote/AndroidLocalBridgeServer.kt) | Separate handler lookup from transport. Wrap in-process MCP handlers with an agent-specific actor and session grant. Do not inherit Mini App or Jarvis identity. No local HTTP loop for internal calls when a typed handler exists. |
| [EngineRunner](../../antiGem/app/src/main/java/ai/antigem/data/teams/engine/EngineRunner.kt) and [EngineSessions](../../antiGem/app/src/main/java/ai/antigem/data/teams/engine/EngineSessions.kt) | Extract host operations for start, attach, send, stop, release, native rekey and snapshot. Existing wrappers are screen-independent in use but rely on Android objects. Do not import the Android ViewModel into Rust or assume every provider can resume. |
| [Device Link service registry](../../antiGem/agy_ide_bridge/pkg/devicelink/services.go) | The inspected registry is read-oriented. Define new operations and revocation contracts explicitly. Preserve service IDs, use the existing authenticated bridge and avoid a second Link executable or public agent listener. |

## Native boundary proposal

Follow [Android JNI guidance](https://developer.android.com/ndk/guides/jni-tips). Prefer a small versioned C-facing boundary with generated Kotlin shims or evaluated bindings. Compare handwritten JNI with generated bindings for safety, cancellation, artifact size and startup. No Rust ABI types, pointers to movable Kotlin memory or exceptions across the boundary.

| Proposed operation | Contract |
| --- | --- |
| `open_host` | Negotiate schema range, available capabilities, private storage root for Rust SQLite and supported limits. Return an opaque generation-tagged handle. |
| `submit` | Receive one versioned command with bounded UTF-8 or binary payload. Return a receipt or structured conflict. No UI thread I/O. |
| `read_events` | Drain a bounded batch since a cursor or request a snapshot. Control and consent events take priority. |
| `reply_host_call` | Resolve a typed transport, storage, workspace or permission request. Reject stale owner, request or capability generations. |
| `read_artifact` | Read a bounded permitted range or pass a scoped descriptor. Keep decoded image ownership explicit. |
| `interrupt` and `release` | Cancel a request tree or detach a viewer separately. Release native buffers exactly once. Quiesce callbacks before freeing handles. |

Start with deterministic serialized envelopes and separate byte buffers for high-volume data. Buffer transport chunks and visible text independently. No crossing per character. Prevent reentrant locks when Rust requests a host callback while Kotlin is consuming events. Scope native resources to an application service or session manager, never a Compose lifecycle alone. Validate lengths before allocation, handle panics at the boundary with a defined safe failure path and avoid unwinding across FFI. Do not assume a fatal process crash is recoverable in-process. Use persisted recovery records.

### Migration order

1. Replay fixture events into an isolated adapter. Add the new type behind an availability flag. Existing chats must still deserialize, open and route without an installed Rust library.
2. Attach one embedded API session. Map optimistic messages, durable queue delivery, disconnect, stop, approvals, artifacts and history. Verify first paint and idle costs before enabling more surfaces.
3. Connect profile editor, inspector, provider picker, permissions, roles, MCP, package and memory management using the same configuration schema as CLI. Add explicit host and owner labels. Protect personal settings. Keep local preferences local.
4. Add native delegation and model selection. Keep current chat IDs valid. Introduce a separate timeline-to-binding table for portable conversations. Existing single-agent threads can retain their original route. Never reinterpret an old enum value or change queued work on restore.
5. Add the ACP picker and Agent MCP facade. Add linked host operations only once the relevant service definitions, policy and recovery mechanisms exist. Preserve working native integrations and keep Local isolated.
6. For actual app changes follow [Settings ownership](../../antiGem/docs/multiplatform_guide/SETTINGS.md), [phase 25](../../antiGem/docs/multiplatform_guide/25.md), [phase 32](../../antiGem/docs/multiplatform_guide/32.md), [app instructions](../../antiGem/AGENTS.md) and [phone evidence](../../antiGem/docs/multiplatform_guide/ANDROID.md). Keep availability consistent across UI, search, restored routes, shortcuts, Jarvis and MCP. Add localized tags and update the app guide at implementation time. Preserve current generated assets.

**Rollback**. Stop admitting new sessions on the affected host, drain or mark active work uncertain, preserve private history and recovery handles and fall back to the existing picker without reassigning chats. A host lacking the Rust engine can show authorized exported history read-only. Never silently send a failed Rust chat to another agent.
