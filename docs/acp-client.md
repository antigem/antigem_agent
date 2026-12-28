# Standalone ACP picker

[Client method ledger](acp-client-v1.md) · [Serving an editor](acp-agent.md) · [Child console](delegation.md)

Use the optional Linux Rust client to connect to a trusted, already installed ACP v1 agent or adapter. It works without a Rust parent model, server daemon or AntiGem app. An external agent may use its own account and incur charges. It can bypass all mediated permissions using the operating system access of its user. Use a separate restricted execution environment when that trust is inappropriate.

## Review a profile

```sh
cargo build -p antigem-cli --features acp-client --release --locked --offline
antigem acp discover REGISTRY
antigem acp digest /absolute/path/to/agent
```

Discovery reads a bounded local JSON snapshot with an `agents` array. It displays ID, name, version and recognized distribution formats. It cannot install anything or copy distribution commands into a profile. The catalog is untrusted. Verify provenance before approving an executable. The digest identifies bytes, without establishing their origin.

Copy [the disabled template](../examples/acp-client.json) to a user-owned 0600 file outside the project. Configure the real absolute executable, verified SHA-256, arguments, account, provider and optional model. Set `disabled` to false only for the profile you want to use. The stable ID and revision are part of the binding. Use the canonical absolute project directory. Keep PRIVATE disjoint, user-owned and mode 0700.

- Select a regular executable ELF owned by root or the user without group or world write access, privilege bits or symlink components. Use the actual adapter binary. No shell parsing or package manager resolution takes place. Each argument is a separate string. The process runs in the selected root with a cleared environment and only the reviewed non-secret `ACP_` entries. Never put credentials in the profile, arguments, URLs or conversation.
- The optional `authentication` ID must be an agent-managed method advertised by that exact peer. Choose it only when the agent's own login is already provisioned. A profile's account label records the intended scope. It cannot prove the actual account used inside a foreign executable. A configured `model` must match an advertised model control and confirmed selection. Omit it for a generic picker session where the agent owns model choice.
- Set `permissions` to offer scoped, one-use decisions. The host discards persistent choices. Set `files` to exact relative project paths for optional file reads. Review each requested excerpt before it leaves the project. No broad filesystem grant, client write or terminal callback is advertised. `form` enables a bounded single text answer. Only grant it to a trusted peer. Do not answer requests for secrets.
- Use `servers` to name allowed MCP declarations. For example `{"docs":{"type":"http","url":"https://example.invalid/mcp"}}`. The stdio form uses `type`, `command`, `sha256` and `args`. Use a verified local ELF, no inherited credential and no shell. Only named selections travel with the session. A remote agent controls the actual launch of passed servers. A review cannot ensure it will honor the declaration.
- `timeout_ms` defaults to 120000, with a range of 100–1800000. Initialize has a 30 s ceiling. A prompt timeout can mean unknown delivery. The client never repeats the prompt automatically.

## Connect and reopen

```sh
antigem acp connect PRIVATE ROOT PROFILE new
antigem acp connect PRIVATE ROOT PROFILE new docs
antigem acp connect PRIVATE ROOT PROFILE load LOCAL_ID docs
antigem acp connect PRIVATE ROOT PROFILE resume LOCAL_ID docs
antigem acp history PRIVATE ROOT PROFILE LOCAL_ID
antigem acp recover PRIVATE ROOT PROFILE LOCAL_ID
```

Each connect prints the exact reviewed launch. Enter the displayed `launch` command in the local terminal to authorize one process. A different digest, program identity, project, profile, account, configured settings or server selection blocks reuse of that local binding. Use `load` for agent replay or `resume` without replay only when advertised. Both require the original selected server IDs. Neither silently starts a replacement session.

Use `options` to see dynamic IDs and choices. For a select use `set OPTION_ID "VALUE_ID"`. For a Boolean use `set OPTION_ID true`. Use `commands` to list available slash commands, `auth` for status, `list` or `list CURSOR` for project sessions, `title TEXT` to rename, and `capabilities` for current grants. Unsupported controls return errors. Peer output is untrusted data. Only local terminal input supplies commands.

Use `send TEXT` to authorize a prompt, including an advertised slash command as text. Review agent-requested choices carefully. Copy the current `choose` ticket and the intended option ID or text answer. Use `stop` to cancel the active prompt and outstanding callbacks. A successful cancellation still cannot prove that a remote service reversed effects. Use `exit` to detach, `logout` to invoke advertised logout or `delete confirm` for an advertised peer deletion. Local retention is independent of peer deletion.

Use the printed **local** history ID for offline reading. An optional trailing numeric cursor pages older records. The history command requires the matching profile identity, account and project but never starts the executable. After unknown delivery, inspect the original agent independently and run `acp recover` while disconnected. Append the reviewed cursor and `applied`, `not-applied` or `abandon` to record the decision. This releases the local review hold without another send. Disable the affected profile to prevent launches. Existing local transcripts and other profiles remain independent.

## Delegate to a selected ACP child

Include both `agents` and `acp-client` in the Linux build. In [child settings](delegation.md) put a profile in the top-level `acp_profiles` map keyed by the exact target ID. Use this structure inside `config` and supply the matching enabled profile separately in that map.

```json
{
  "revision": 1,
  "targets": {
    "review-peer": {
      "host": "desktop",
      "backend": {
        "kind": "peer", "protocol": "acp", "profile": "reviewer",
        "revision": 1, "account": "work", "provider": "local-adapter",
        "model": "review", "estimate_micros": null
      }
    }
  },
  "roles": {
    "review": {
      "name": "Review", "allow_unmediated": true,
      "select": {"mode": "pinned", "target": "review-peer"},
      "targets": ["review-peer"], "tools": ["acp_permission"]
    }
  }
}
```

Remove file grants and disable forms for a child. An ACP child cannot inherit those picker callbacks. Use the child console or a separately configured model session. Review the assignment, executable and exact outgoing task. A permission request needs both the role tool and profile permission switch. The coordinator debits its tool allowance and asks the authenticated operator. Omitting the role tool prevents those grants. No recursive child, hard spend limit, unverified worktree or unapproved model fallback is eligible. Progress and spend are scoped to the selected tree. Uncertain uploads stay in review. Costs incurred outside that tree are unknown.
