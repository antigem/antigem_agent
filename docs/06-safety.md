# 06 · Permissions, hooks and privacy

[Overview](../README.md) · [Tools](05-tools.md) · [Examples](../examples/walkthroughs.md)

[Linux implementation and controls](policy-guide.md) · [Sample policy](../examples/policy.json)

## Threats and guarantees

A model can make mistakes. A repository, skill, web page, MCP result, memory or child message can contain hostile instructions. A legitimate command can be unsafe with an empty variable or the wrong working directory. A terminal, plugin, upload or trace can leak data even if the model never asks for a password. Keep policy enforcement independent of prompt text.

Use [OWASP command defenses](https://cheatsheetseries.owasp.org/cheatsheets/OS_Command_Injection_Defense_Cheat_Sheet.html), [LLM tool boundary guidance](https://cheatsheetseries.owasp.org/cheatsheets/LLM_Prompt_Injection_Prevention_Cheat_Sheet.html), [logging exclusions](https://cheatsheetseries.owasp.org/cheatsheets/Logging_Cheat_Sheet.html) and [MCP security guidance](https://modelcontextprotocol.io/specification/latest/basic/security_best_practices) when deriving test fixtures. Filters cannot prove arbitrary shell safety or identify every sensitive value. Deny access at the source for material that must remain private.

## User policy

**Default for a new Coding profile, approved in [D05](../DECISIONS.md#accepted-p00-decisions).** Allow ordinary local reads within user-granted project roots after protected-path filtering. Ask before edits, command execution and external transfers. The first milestone offers direct file tools only. When commands become available they require confirmation by default.

Reading a permitted file locally can proceed immediately. Sending its excerpt to an API needs separate consent covering the content and destination. Present the exact transfer or an explicit bounded grant with expiry. A new account, host, recipient or data category outside that scope requires a fresh decision. In a noninteractive session with no matching grant, leave the action pending for an authorized reviewer or refuse it.

Provide **Read only**, **Ask before changes**, **Trusted project** and **Custom** starting policies. Trusted project can allow named, bounded operations. Never grant arbitrary network, secrets or administrator rights just because a directory is trusted. Let a user choose per host, root, path, executable, argument pattern, tool, role, origin, package and cost. Include named exclusions, expiry, maximum uses and positive/negative examples with a non-executing simulator.

Policy outcome precedence is **unavailable or hard deny → deny → ask → scoped allow → default**. Denials include disallowed data flows. Apply the strictest applicable constraint across authorities. Default unknown effects to Ask, or deny when the intended containment cannot be provided. Ask offers once, this run, scoped rule or deny where allowed. Display a rule diff before saving. A plugin cannot write approval rules and a command hook cannot grant itself capabilities.

### Decision sequence

1. Resolve an authenticated actor, host, workspace, tool revision and scope. Check that the requested action itself is eligible. Block hard denials before any hook sees data. Match against typed input. Parse potential effects and collect reasons.
2. Send the minimum sanitized payload to eligible hooks. Apply a bounded series of proposals. Keep original and effective intents visible. A hard refusal remains final. A safer alternative can be proposed as a new call.
3. Resolve working root, executable, arguments, inputs, destinations, environment, redirection and affected resources. Revalidate casing and platform path rules on the execution host. Reject unknown behavior in strict mode. Inspect all stages of compound actions. Deny malformed encodings, expansions with unknown targets and ambiguous path identity for destructive operations.
4. Decide using current effective permissions and verify that host isolation meets the requested policy. Show a structured preview of arguments, diff, file count, symlink behavior, execution location, expected data transfer, time and spend. Keep untrusted descriptions visually distinct from trusted consequences.
5. Bind the decision to actor, requesting parent/child, host generation, workspace root identity, executable identity, tool and schema revision, normalized arguments, files and versions, destination and account, policy generation and deadline. Consume a one-shot approval atomically. Validate again immediately before execution with handle-relative filesystem operations where available. A stale decision returns to review.
6. Journal, dispatch and supervise. Cap output and runtime, reap the process tree where supported, retain effect receipts and record ambiguous completion. Recheck visibility and destination of the result before releasing it. A post-hook failure cannot transform a committed write into an automatic retry.

## Command safeguards

Prefer native search, file, diff and checkpoint tools. For shell-free commands use an exact executable identity, explicit argument vector, controlled environment, trusted working root and optional isolated sandbox. Treat shell parsing as a risk signal. Enforce filesystem and network boundaries with host facilities when required. A process can execute other programs and read inherited data even if its initial arguments look harmless.

| Situation | Proposed response | Explain to the model |
| --- | --- | --- |
| Empty deletion target such as `rm ""` or an unresolved path variable | Block before dispatch. No claim that an empty literal itself deletes a directory. | Resolve one concrete target under the project. List it and propose reversible removal. |
| Recursive or force deletion of root, home, mount, workspace root or unknown expansion | Hard block the agent operation. | Name the affected scope without disclosing protected paths. Request a narrower action. |
| Deletion of several generated files | Prefer explicit preview, file-count and byte limits, reversible trash and an exact confirmation. | Scope the cleanup to known outputs. |
| Overwriting changed files, reset, history rewrite, broad cleanup or remote publication | Show user edits separately, require an operation-specific grant, offer a checkpoint or new worktree. | Preserve uncommitted work and explain effects. |
| Compound shell, script interpreter, dynamic wrapper or repository-controlled build tool | Analyze all visible pieces, classify unknown pieces conservatively. A permitted prefix cannot authorize arbitrary nested actions. | Use a narrower typed tool or request isolated execution. |
| Credential access, installing software, permission change or network transfer | Require explicit source, destination and purpose. Block protected credential roots and unspecified external recipients. | Ask for an authorized handle or a scoped alternative. |
| Host cannot enforce requested isolation | Suppress or reject the capability. | Describe the missing host guarantee. Never reroute. |

Offer structured feedback such as `reason=ambiguous_target`, `retryable_after_change=true`, `suggestion=list_candidates`. Rate-limit repeated rejected attempts. The user may choose a different policy through trusted controls. A model instruction has no authority to release a block. A checkpoint helps recovery from file edits but cannot reverse a purchase, upload, process or push.

## Secret and data controls

**Keep separate decisions for reading locally, sharing with the model, sending to another service, saving, exporting and delegating.** A file readable by local search need not be sent to an API. A model may receive a count without receiving matching lines. Introduce a per-profile private path list and named value rules with actions block, replace, ask or allow only an exact destination. Default protections cover credential stores, key directories, dotenv content, token files and secret headers. Add project-specific patterns and manual selections.

| Boundary | Enforcement |
| --- | --- |
| Credential entry | Store in OS vault or an explicitly chosen secure backend. No plaintext key in project files, CLI arguments, process logs, session history or exports. Android can reuse [BoundSecrets](11-integration.md). Show binding, scope and rotation time. |
| Workspace | Filter traversal, search, snippets, tool output, diagnostics, filenames, Git history, archives, checkpoints, generated files and symlink targets. Separate execution root and private configuration. Do not inject the full parent environment. |
| Model | Scan all assembled fragments including user text, expansions, memory, tool descriptions, schema examples, errors, stdout/stderr, media references and history. Propagate sensitivity labels through transforms. Use stable, run-scoped non-reversible placeholders and show a redaction diff. |
| Tools | Give a credential-using tool an opaque, destination-bound reference through an approved argument slot. The model cannot resolve it. Never substitute a secret in an arbitrary model-supplied string. Scope headers, command input and network access independently. |
| Other agents | Recalculate data eligibility per child, host and model. A same-project child on another provider counts as new disclosure. Deny uncapped external executables when the promised data boundary cannot be enforced. |
| Trace and retention | Mask before persistence, UI, logs, telemetry and exports, including rejected inputs, provider echoes, URLs and hook errors. Keep protected continuation fields opaque and outside normal search. Tracing may be disabled. |

Use exact registered secret matches before configurable patterns, bounded detectors for common formats and optional entropy warnings. Process chunks with enough lookbehind and lookahead for bounded rules. Never flush a possible partial match to an untrusted sink. Buffer a bounded complete unit or block it when safe streaming is impossible. Bound regex complexity and time. Strip terminal control sequences from display and inspect normalized text as well as raw boundaries. Never promise detection in encrypted archives, arbitrary transformed values or screenshots. Default to excluding sensitive binaries. Offer manual review of selected derivatives. A strict privacy profile denies unmediated shells and unrestricted egress.

## Hooks

Take inspiration from [Claude Code](https://code.claude.com/docs/en/hooks), [Pi](../research/reference-agents.md) and [OpenCode plugins](https://opencode.ai/docs/plugins). Use typed event schemas with a documented compatibility level per importer.

| Event family | Examples | Permitted response |
| --- | --- | --- |
| Lifecycle | Session start/resume, turn start, user submit, context build, pre-send | Add a labeled fragment or propose a bounded change when authorized, request review, deny. Run before sealing the preview. |
| Tools | Pre-tool, approval requested, post-tool, tool failure | Suggest argument replacement, deny, request review, filter returned output, attach advice. Never forge a result or grant. |
| Workspace | Before patch, after write, before command, job finished | Validate scope, suggest a formatter or schedule a separately authorized action. |
| State | Before/after compact, memory proposed, delegation start/stop, handoff preview, MCP change | Veto exposure, request review or attach data allowed by the user. |
| End | Stop, cancel, error, budget reached, session close | Observe final state and clean up. No recursive extension of a stopped task. |

Compile simple declarative rules once per revision. Index matchers by event, action and scope. With no subscribers take a cheap empty lookup and allocate no payload. Run deterministic transforms serially in stable priority and registration order. Revalidate each patch. Reject conflicting writes to the same field unless explicitly ordered. Provide observe-only hooks with bounded queues and no authority over completed decisions. Disallow infinite recursion using a causal ID, visited handler set, depth and event budget.

An optional embedded script shares [workflow restrictions](05-tools.md). External commands, HTTP hooks, third-party runtimes and model-backed hooks require separate grants, timeouts, payload caps, explicit destinations and a cost line. Enable them only per trusted host. No process per event for built-in checks. A persistent worker needs an explicit lifecycle and reset between identities. Treat raw hooks as installed code. Mandatory approval/validation hook failure blocks the action. Optional observer failure is visible and non-blocking. No later hook can cancel a denial.

**Acceptance**. Simulate empty path, symlink swap, changed working directory, competing edits, nested calls, command rewrite after a preview, late cancellation, hook timeout and adversarial content in an MCP description. Seed synthetic secrets across chunk boundaries, names, encodings, logs, previews, retrieval and handoff. Verify no forbidden sink receives the canary. Report residual exposure for unrestricted external runtimes.
