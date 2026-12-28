# Host operations and linked histories

[Host source](../store/src/hosts/mod.rs) · [App integration map](11-integration.md) · [Fixtures](14-offline-testing.md#p19-host-operations)

## Standalone boundary

The Rust service accepts **already authenticated, named operations**. It has no listener, network discovery, pairing, tunneling, arbitrary shell or credential transport. Direct CLI use, embedded sessions and local replay do not need this service. A connected viewer gets no grants automatically.

At the read-only source review on 28 December 2026 the sibling app's [service registry](../../antiGem/agy_ide_bridge/pkg/devicelink/services.go) and [dispatcher](../../antiGem/agy_ide_bridge/pkg/devicelink/dispatch.go) offered device metadata, aggregate agent status, project lists and project subscriptions. The [operation vocabulary](../../antiGem/agy_ide_bridge/pkg/devicelink/permissions.go) is broader. The Rust adapter does not extend that Go table. Actual registration, peer identity, trusted OS controls, Device Link routing and installed runtime verification remain separate app work. The local JSON payloads here cannot be sent directly to the existing v1.1 service dispatcher. Preserve its method numbers and binary formats.

## Capability bounds

`antigem hosts matrix` prints all 18 combinations. These are policy ceilings. A host must also have the required implementation, OS permission, verified resource, active registration and approval. The following labels are used by the Rust API and registration JSON.

| Execution platform | Project root | Additional eligible services with that root |
| --- | --- | --- |
| `android_arm`, `android_arm64`, separate `android_x64` | `document` | Registered Android text reads and saves, decisions, foreground camera with human consent |
| `termux` | `termux` | Termux-local reads, saves, decisions and approved process definitions |
| `chroot` | `chroot` | Selected root's reads, saves, decisions and approved process definitions |
| `linux`, `mac_os`, `windows` | `desktop` | Desktop-local reads, saves, decisions and approved process definitions |
| `headless_linux` | `server` | Explicit server-root reads, saves, decisions and approved process definitions under operator policy |

Every platform also has a `chat_only` root. Its possible services are `history`, `send`, `inspect` and `cancel`. The project-root combinations include those same services. The runtime-specific set uses `read`, `save`, `decide`, `process` and `camera`. Access to one runtime, root or direction confers no other access. The camera stays on the Android installation. Termux and chroot use separately registered identities even when physically on the same phone. A phone requesting a PC operation remains a viewer. No Linux process permission is inferred from Android storage access.

The execution host owns its engine, private store, credentials and final consent policy. Registration requires all four explicit owner IDs to agree with the session host. This version does not support splitting those authorities. A brokered decision still needs approval by the execution host. Do not use viewer-local settings, display names, IP addresses, project listing IDs, raw paths or a different host's keys to substitute for missing authority.

These capabilities were exercised with isolated virtual identities. Platform names do not establish OS compatibility. Rust storage currently requires the private Unix directory contract. Android services, managed Termux and chroot processes, physical device behavior, a Windows storage backend and a live Go transport are unconfirmed.

## Local operator

Choose a private store and an existing operator session. The following synthetic configuration illustrates one server. The session's real host ID and pinned profile revision must match. The adapter must bind the opaque resource to the verified workspace on that host. Do not put secrets, service addresses, commands or paths here.

```json
{
  "platform": "headless_linux",
  "root": "server",
  "execution": "server",
  "storage": "server",
  "credentials": "server",
  "consent": "server",
  "resource": "resource-id",
  "revision": 1,
  "profile_revision": 1,
  "enabled": ["send", "history", "save", "cancel", "inspect"]
}
```

```sh
antigem hosts matrix
antigem hosts PRIVATE SESSION check < host.json
antigem hosts PRIVATE SESSION register < host.json
antigem hosts PRIVATE SESSION status < host.json
antigem hosts PRIVATE SESSION disable save < host.json
antigem hosts PRIVATE SESSION enable save < host.json
```

- `check` validates the owner and service bounds. It opens the usual private store and does not register the service. `register` installs the descriptor only. Nothing connects, executes or grants permission. For a configuration change raise its revision. Rolling back a profile revision or replacing the selected resource, platform or root is refused. Use a new, independently registered session for a different identity.
- `status` requires the installed configuration. It reports the target, enabled services and outstanding receipt metadata. The local operator commands need exclusive service ownership. When a former service owner is gone, reopening retires unissued grants and holds issued calls for review. A busy service must use its own trusted control surface. A disabled capability stays disabled after restart and registration updates.
- Examine the **original** host's engine, workspace journal and effect first. Use `antigem hosts PRIVATE SESSION resolve DIGEST applied < host.json` only for an observed success. Use `rejected` for a confirmed rejection or `stopped` for a confirmed stop. The digest comes from the outstanding receipt. None of these commands execute the operation. If the outcome is unknown, keep it under review.
- To permanently remove a settled registration, use `antigem hosts PRIVATE SESSION retire confirm < host.json`. It requires an idle, drained, disconnected host. It removes the linked receipt journal, preserves the local session and retires the service ID with a digest. Retain necessary evidence before retirement. Prefer per-capability disable for reversible recovery.

## Adapter contract

The [host API](../store/src/hosts/) is the receiving side of a future registered bridge handler. The trusted host is responsible for a real clock, trustworthy channel facts and OS enforcement. A downloaded profile or a peer message cannot invoke operator methods. Keep the service and its private state behind the authenticated broker.

1. **Open locally.** Register or reopen a scoped `SqlStore` with `Authority`. The service owns one exclusive session lease. Report verified availability for the exact resource. Bind a monotone credential revision and expiration locally. The vault never exports a key. Let Android focus loss invalidate active decision and camera grants.
2. **Bind one direction.** The receiving bridge supplies installation identity, profile ID, pin revision, authenticated actor and principal kind, plus a connection generation. Resolve the service resource locally. Reject repeated or older generations. The viewer builds an independent `Channel::viewer` from its verified facts. The opaque server token is local. The independently computed scope is only a routing check.
3. **Review exact data.** The service accepts strict schema 1 frames of at most 32 KiB. Each carries the scoped generation, request ID, deadline and one typed operation. Supply a positive remaining deadline of at most 60 seconds. File handles and process definitions must resolve in the local handler. No arbitrary file path, process arguments, callback destination, role elevation or onward peer forwarding is an operation. Review the exact text, digest, revision, target and purpose. A visible decision covers only the existing, matching engine approval on the originating actor's turn.
4. **Authorize or decline.** The owner confirms the exact review stamp. A reviewed decline yields a terminal refusal receipt. For a headless service use a local rule evaluator with `provision_once` and `from_policy` for one exact operator key, up to 16 at a time. Keys expire within 60 seconds and cannot survive reconnect. The host must separately review whatever rule supplies a key. Never accept one from a frame. Interactive approval on headless is denied. A missing policy does not trigger a phone callback.
5. **Admit once.** `begin` returns an existing receipt or a single ticket. Payload changes conflict. The journal holds a digest, scope, trust revision, operation, owner, decision stamp and state. A rotated pin cannot inspect or reuse the old request. No prompt, file, key or process output enters this journal. Data work has one active slot per authority. A session writer claim and overlapping portable handoff are fenced.
6. **Run under the original lease.** Pass a prompt or decision to `accept` with the exact engine and store. A prompt receipt confirms durable local acceptance only. Provider and tool approvals still apply. For a platform operation use `dispatch`, `enter` once, then `checkpoint` immediately before each short commit and `finish` with the observed outcome. The execution adapter must recheck its bridge lease, exact workspace, OS grant, file version and local safety policy under its own effect lock. It must honor the cancellation signal, supervise cleanup, and filter the complete source before returning an approved text range. Reads return at most 8 KiB. Other effects expose receipt status only. Ambiguous outcomes stay under review.
7. **Stop and reconnect.** The local owner can interrupt, revoke availability, disconnect or disable a service without waiting for a viewer. Call `expire` at the next grant or credential deadline and revalidate on use. `control` handles scoped status and cancellation of pending platform work. `stop_turn` targets only the Rust run admitted by that same authenticated origin. Issued work stays held until cleanup is confirmed. After reconnect obtain new grants and inspect by original ID. A missing acknowledgement is never a retry decision.

## Flow control and history

Pull from an approved `History` subscription. Each page contains at most 16 contiguous event positions and fits a single 32 KiB payload. An unacknowledged page is reoffered byte-for-byte. No producer queues another one behind it. At most 16 readers can retain a page on an authority. Admission charges the host memory pool. Small cancellation, receipt and approval reviews use protected capacity, with two outstanding per class. Full history buffers cannot consume those slots. The embedding bridge still controls framing, scheduling, heartbeat and transport limits.

The page is a display projection. It reports activity, decisions needed and terminal state. Completed turns may include the screened original question and last complete answer, at most 4 KiB each. Oversized or ineligible text is withheld. Individual stream fragments, incomplete responses, tool arguments and results, credential handles and native continuation state are never projected. A revoked history invalidates a held page. For approved original detail use the owning store. This channel does not expose a complete database export.

`Directory::consume` checks the scope, subscription, contiguous sequence and owner generation. Render callbacks must durably accept an ordered range and deduplicate by view revision and sequence across crashes. Only after callback success does the viewer persist the cursor and page digest. The returned acknowledgement must match the offered digest, subscription and end position. A failed render leaves the earlier cursor in place. If a reconnect or retention gap prevents continuation, obtain a fresh approved snapshot from the original authority. Do not skip missing positions or advance another host's cursor.

## Switching installations

Use one private database per installation. The viewer's `Directory` stores references and cursors, without copying credentials, messages or remote queues. `stage` prepares an exact old and new endpoint review. `select` commits only the expected version and approved stamp. Keep old drafts and pending operations at their source. Disconnect the previous link before switching. Existing standalone queues and active work must be settled first.

Journal `sending` before bridge delivery. Clear it with `received` only after an authenticated final receipt matches the request, digest, owner and channel. A new writer on the very same resource can supply a verified predecessor receipt through `recover_receipt` without activating itself. A changed trust identity, unknown result or unreachable authority can leave the view held for manual inspection. Preserve the original binding. Do not substitute a local save.

Each activation starts an independent view version at cursor zero. Inspect old versions through `previous`. Returning to an earlier host requires a new review. A link outage changes availability only. Separate local and offline sessions remain usable. Readable history remains with the original installation unless a separately authorized export was made. There is no automatic migration of app data or grants.
