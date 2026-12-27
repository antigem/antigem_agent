# 13 · How the agent should perform a coding task

[Overview](../README.md) · [Tool contracts](05-tools.md) · [Evidence](12-acceptance.md)

The primary product test is whether a user gets a correct, understandable change without paying for unnecessary context or losing work. This page defines the end-to-end task that connects individual features.

## What to borrow

- [Aider’s repository map](https://aider.chat/docs/repomap.html) selects important symbols and relationships under a token budget. Its [edit formats](https://aider.chat/docs/more/edit-formats.html) demonstrate how returning only the changed region can reduce generated text. Start with focused search. Add a map only where it improves completion.
- [Codex instruction discovery](https://developers.openai.com/codex/guides/agents-md) illustrates hierarchical workspace rules. Show active files, order, scope and overrides in the prompt preview. A file directing the agent to run a command cannot by itself authorize that command.
- [Cline checkpoints](https://docs.cline.bot/core-workflows/checkpoints) illustrate file recovery independent of the main repository history. Prefer scoped preimages in the first implementation to avoid copying an entire phone workspace. Disclose what is and is not protected.
- [Aider’s lint and test flow](https://aider.chat/docs/usage/lint-test.html) suggests a short corrective loop driven by diagnostics. Respect the workspace’s verification instructions, the user's exact request and tool policy. Never infer authorization to install dependencies or run tests.

## A task from request to review

Imagine the request “Fix duplicate entries after reconnect, keep the existing public API and show me the diff.”

1. **Understand scope.** Capture the goal, immutable user constraints, candidate workspace and approved actions. The user can choose Ask, Plan, Edit or a custom role. Ask and Plan can withhold write capabilities entirely. Accept steering at a safe boundary. Label work that may have started before a stop request.
2. **Find the relevant implementation.** Start with a selected file, stack trace or symbol the user provided. Inspect permitted directory and manifest metadata. Find the reconnect handler, replay cursor, call sites and nearest tests. Request only relevant ranges. Load narrower applicable project rules before proposing changes. No repository-wide embedding pass.
3. **Explain the hypothesis.** Show the trace or code location supporting the duplicate-entry explanation. Separate facts from a proposed cause. Ask for missing reproduction details only if materially necessary. Offer a plan on multi-file or high-impact edits.
4. **Read before writing.** Capture a revision for each affected document, including editor overlays provided by the host. Reuse known unchanged ranges. If the same path has divergent buffer and disk content, require a target choice or use the editor API with version checks.
5. **Prepare edits.** Match exact context, preserve formatting and line endings, stage the proposed post-image and validate paths and resource limits. Show one coherent diff grouped by root and file, marking user work and generated files. Show any test additions separately from running them.
6. **Approve and apply.** Revalidate policy and file revisions immediately before each effect. Save protected preimages and journal progress. Track the actual changed regions, partial successes and any files skipped after a conflict. Recompute the final diff against the user's starting state.
7. **Gather evidence.** Prefer existing authorized diagnostics or a specific user-authorized validation command. Record command, working directory, actually observed exit and bounded output. A formatter, build system, compiler or language server can execute code or change files, so grant each operation deliberately. If verification is unavailable, state the remaining uncertainty.
8. **Return a concise report.** Identify the change, why it helps, exact files, evidence and limits. Offer inspect, revert selected changes, continue, request a reviewer or hand off. Do not auto-commit, push or install anything. Suggest durable memory only for genuinely reusable decisions.

## Context acquisition tiers

| Tier | Method | Cost control |
| --- | --- | --- |
| 0 | User selection, active diff and named paths | Explicitly shared content only. Never scrape unrelated editor tabs. |
| 1 | Native filename, literal and bounded regex search | Respect ignores, private paths, generated files, binary checks, cancellation, result counts and maximum bytes. |
| 2 | Existing host symbols, definitions, references and diagnostics | Query an existing trusted service by document version. Distinguish missing support from no matches. |
| 3 | Optional compact repository map | Derive a limited set of relevant definitions and dependencies. Key by project, grant generation, document revisions and parser version. Keep a byte and token budget. |
| 4 | Optional embeddings or specialist investigation | Separate approval, account and cost. Trigger only after user selection or a configured evidence-based rule. |

A map should contain path, symbol, signature and reference location first. Fetch function bodies only on demand. Use deterministic scores from explicit mentions, current errors, neighboring dependencies and relevant changed files. Drop irrelevant subtrees before expanding a prompt. A user can disable automatic context, inspect selected files and exclude one. Revalidate index hits against actual content and grants. Do not disclose private filenames via suggestions or counts.

Start with a sparse index for already visited files and obtain host notifications where available. Refresh touched documents incrementally. Avoid a filesystem watcher per conversation. Use a bounded shared cache per compatible workspace and authorization scope. Avoid including language parsers for every ecosystem in the base Android binary. Measure warmed versus cold map cost, stale matches, useful-file recall, tokens, extra turns and time to first correct diff before making maps a default.

## Precise patches and conflict handling

| Condition | Required result |
| --- | --- |
| Search text matches twice, context is stale or range is out of bounds | Reject the ambiguous edit and request a narrower read. No fuzzy patch to the closest match. |
| File has a BOM, mixed line endings, missing final newline or a non-default encoding | Preserve unrelated bytes. If lossless editing is unavailable, explain and ask for a supported approach. |
| File is a symlink, hard link, submodule, mount boundary or case-only rename | Resolve effect on the execution host. Require explicit safe support or refuse. |
| User edits while the model streams | Re-read and rebuild against the new revision. Show a new diff. Old approval cannot carry across. |
| Several edits must succeed together | Validate and stage all first. Use a real host transaction where available. Otherwise explain the partial-failure window and journal per-file outcomes. |
| Third file fails after two writes | Stop dependent writes, show exactly what succeeded, and offer a reverse patch only where the current revision still matches. |
| User wants to revert one agent change after later manual edits | Use a three-way comparison. Preserve unrelated work. Ask for conflict resolution rather than overwriting the newer file. |
| Shell changed unrelated files | Attribute only observed differences. Never claim complete rollback of an opaque command, remote call or external side effect. |

Store each checkpoint with root, document version, before/after references, operation ID, actor, time and retention status. Keep content within an approved private store. If a protected path may not be copied, explain the recovery limit before the action. Reuse an existing AntiGem checkpoint by key where possible. Record explicit restore operations as new changes. Restoring files and branching a conversation are independent user choices.

## Evaluation corpus

Start with deterministic, synthetic tasks and a known-good result. Later add real repositories only with access and permission. Include a small isolated bug, a duplicate symbol in two modules, a large monorepo with generated folders, mixed-language files, stale diagnostics, a dirty working tree, two conflicting children, an incomplete provider stream and a private path adjacent to a relevant match.

Measure correctness against expected behavioral checks, unintended edits, preservation of user work, files inspected before the first useful patch, bytes read, model input, output, tokens spent on rejected edits, approval count, recovery success, time to result and required human repairs. Compare focused search, repository map and optional semantic retrieval on the same corpus. Keep a feature opt-in if it increases resource use without a consistent task-level benefit.

**Placement**. P03 covers exact reads, revisions and one-file patches. P06 covers jobs, conflicts and restore. P08 adds map and context experiments. P12 adds concurrent writers. P14 handles live document versions. Include these fixtures in A05–A07, A11, A17–A18 and B03, B06, B08.
