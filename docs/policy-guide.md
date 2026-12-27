# Linux permissions, hooks and supervised jobs

A normal Coding session exposes native workspace tools. It cannot run an executable unless the owner supplies a separate local policy with an exact executable and argument grant. Approval of a model request, a role or an edit does not authorize a process.

## Preview a policy

Use the default desktop build. Copy [the sample](../examples/policy.json) to a private user-owned file of mode 0600 outside the project, with no symlink or hard link. The sample configures read and edit decisions and two hooks without enabling any program.

```sh
antigem policy capabilities
antigem policy preset read_only
printf '%s' '{"id":"test","name":"search","arguments":{"text":"revision","limit":20}}' | antigem policy check POLICY
antigem code PROFILE ROOT PRIVATE POLICY
antigem resume PRIVATE ID PROFILE ROOT POLICY
```

`policy check` reads a typed proposal from stdin. It reports rule matches and proposed arguments without dispatch. Its simulated actor is `operator` on `desktop` with a synthetic `dry` workspace. A real session also validates the actual root, file revision, binary identity, journal and current approval. The policy file is read on launch. Stop and reopen to adopt an edited file.

The presets are `read_only`, `ask`, `trusted` and `custom`. Read-only disables edits and programs. Ask is the default. Trusted permits naming explicitly trusted processes. Custom requires matching rules for every tool. Hard restrictions, private paths and denials always win. A matched allow cannot suppress mandatory edit or process approval. The exact actor, host, session, generation, proposal and policy revision remain bound until consumption. A rule can further restrict actor, host, workspace, account, origin, role, tool, program, complete arguments and path prefix. Use `expires_ms` as an absolute Unix millisecond limit, `max_uses` as a per-loaded-policy use limit and `approval_ms` for a shorter confirmation window up to 60 seconds.

## Hooks

Rules and hooks need unique IDs. Hooks run by priority with declaration order as the tie breaker. A pre-tool hook can deny, ask, observe or replace a supported argument. A replacement requires the field to exist. Only one rewrite may touch a field per proposal. Original and effective arguments are checked and shown. Refuse ambiguous targets, protected data and invalid combinations before running a tool.

`submit` and `prepare` hooks support labeled prompt changes using `append_instruction`. The prepared request remains inspectable. `pre_tool`, `before_patch`, `before_command` and `approval` cover proposals. `post_tool`, `tool_failure`, `after_patch` and `job_finished` can withhold or filter output. A failed post-action filter cannot undo or repeat a committed effect. `cancel` and `finish` are terminal observations. Optional hooks are observation-only. External hooks, raw shells, PTYs and general network tools have no grant on this host.

## Program grants

Use `antigem policy digest /absolute/executable` to inspect a binary you already trust. Under `programs` add a stable name and a record like the following. Substitute the real binary and digest. Never put secrets in a policy, environment or argument list.

```json
{
  "executable": "/usr/bin/example",
  "sha256": "replace-with-a-reviewed-64-digit-hex-digest",
  "arguments": [["--version"]],
  "environment": {"LANG":"C"},
  "isolation": "required",
  "read_only": false
}
```

- Each allowed vector must match in full. Approval is still required. There is no shell, inherited environment, user-supplied working directory, interpolation, stdin, package installation or automatic retry. The host supplies a fixed search path and only requested names from the environment allowlist. The runner rechecks the executable digest and identity at dispatch.
- Required isolation uses a separately available [Bubblewrap](https://man.archlinux.org/man/bwrap.1.en) helper, namespaces, an empty workspace, a temporary directory and read-only system binaries. This mode accepts executables beneath `/usr/bin/` and does not mount the project. The capability report checks prerequisites. Kernel or local policy can still prevent launch. Failure never enables an unrestricted fallback.
- **Trusted process** is an explicit trust decision. In `trusted` or `custom` mode, `isolation: "trusted_process"` allows that binary to run as your account in the project. It can access files and networks outside the agent's checks, including through repository configuration or descendants. A read-only declaration here is an owner assertion for conflict scheduling. It is not OS containment. Avoid untrusted projects. Only opt in after reviewing the executable, inputs and project. The built-in checks are conservative and cannot prove arbitrary program safety.
- Use `job_slots` for the active limit and `job_timeout_ms` for the maximum runtime. Verified executables run in dedicated process groups. The monitor waits on a Linux process descriptor, cancellation channel and two nonblocking pipes. Output is drained into bounded buffers, screened before range access and marked truncated on overflow. A process that deliberately escapes its group may outlive a trusted launch. After a process crash, inspect the project and OS before continuing.
- During a coding turn use `/jobs`, `/output JOB OFFSET` or `/stop-job JOB`. Jobs do not generate extra model calls. The session cancels and joins outstanding jobs on ordinary exit. Detailed output is volatile. `antigem sessions PRIVATE job ID JOB` reads a scoped durable result. A missing finish receipt is unknown. The start record establishes intent only.

## Git and checkpoints

The optional `git` policy uses the same program shape with `/usr/bin/git`, its verified digest and trusted-process isolation. Put exact operation names in one-element vectors. Available operations are status and short log, plus diff, blame, stage and unstage for a single eligible path. The latter two change the Git index and require `read_only: false`. The host builds the complete argument vector and checks repository state again. Treat repository-configured helpers as trusted code. No arbitrary Git arguments, publication, reset, deletion or commit is exposed.

An approved workspace edit saves the preimage and the resulting revision independently of Git. `restore_checkpoint` requires the original session, a fresh read revision and a new reviewed diff. It can reverse a unique changed range while preserving unrelated later edits. Ambiguous changes require manual reconciliation. An opaque process has no general file rollback guarantee.

For recovery omit the policy or build with `--no-default-features --features network` to keep the native coding path without job support.
