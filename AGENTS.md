# Working on AntiGem Agent

## Start or resume

1. Read [progress.md](progress.md) for the current step, the latest handoff and the next action. Follow the user's current scope. A status question alone requires no changes.
2. Open the relevant [roadmap phase](ROADMAP.md), its design pages and [decision sheet](DECISIONS.md). Check the live files before relying on an earlier handoff. Preserve unrelated changes.
3. For platform-dependent work, follow the [confirmed P00 choices](DECISIONS.md#accepted-p00-decisions), review the [app integration map](docs/11-integration.md), [multiplatform guide](../antiGem/docs/multiplatform_guide/README.md) and existing services. Ask only about a genuinely new or conflicting platform decision. Follow the [app's own instructions](../antiGem/AGENTS.md) when working in that repository.

## Local phase commits

The owner grants standing permission and **requires the AI to make one local Git commit per completed phase** in this repository. Do this automatically, without asking again, after all of the phase's tests pass and nothing in the phase remains open. Finish that commit before starting another phase, even if one request covers several phases. **Never push, publish, synchronize to a remote or open a remote pull request. The user handles all pushes.**

1. Establish the phase ID, target and required tests from [ROADMAP.md](ROADMAP.md) and the applicable evidence criteria. Keep unrelated user changes separate. Do not combine multiple phases into one commit.
2. Finish every numbered item and the offline check for the agreed scope. Record actual results for all required tests against the final change, including applicable regressions. If a required check failed, was skipped, blocked or never ran, or any phase work remains, leave it uncommitted. Do not silently narrow scope to get a pass. P00 has a design review instead of an executable suite. It still requires all decisions and exit criteria for the phase.
3. Complete the exit review. Update the checkboxes, [progress](progress.md), [evidence](evidence.md) and handoff in the same change. Record the planned commit subject in the handoff. Include a short description of the work and the tests that passed in the commit message.
4. Review the change set and select only this phase's files or hunks, including its tests and documentation. Preserve unrelated staged and unstaged edits. Exclude secrets, private logs and generated build outputs. If isolation is unsafe, report the specific conflict and keep the commit pending. Never discard unrelated work or bypass hooks.
5. Use local `git commit` with a subject like `P02: Add streaming provider requests and retry controls`. If it fails, resolve the local issue within scope or report the blocker. A failed commit leaves the phase pending. Report the successful short commit ID, phase ID and test results to the user. Do not create another commit solely to record its own hash. Use local Git history to recover that ID later.

For a reopened phase, keep the original commit intact and create a new focused fix commit after the same checks pass. Repeated P20 reviews identify the release target in the subject. Do not amend or squash other phases. A locally committed phase is complete without a push.

## Leave a usable handoff

- After substantive work, update the existing step checkboxes in [ROADMAP.md](ROADMAP.md) and the matching totals, phase state and next action in [progress.md](progress.md). Do this even if work stops partway through. Do not start a new progress file for each AI.
- For partial work, name the completed portion, remaining portion, affected files and recovery point. Keep the parent step open. A plan, code change, passing simulation and confirmed live integration are different kinds of progress.
- Add dated results to [evidence.md](evidence.md). Link the result from the phase row or handoff. If no verification ran, say so. Never infer a successful run from source inspection. Keep provider and device evidence tied to the actual scope.
- Follow the [offline testing design](docs/14-offline-testing.md). The planned `cargo sim` interface is not available until implemented. The local commit authorization above is independent of permissions for builds, tests, installs, API spend and releases. Follow the user's applicable permissions.
- Record accepted architectural choices in [DECISIONS.md](DECISIONS.md), including what remains open. A recommendation is not a decision. Keep credentials, personal paths, prompts and private transcripts out of shared records.
- If an earlier step regresses, reopen its affected checkboxes, record the reason and update dependent evidence. Preserve previous handoffs so the next contributor can see what changed.

At the end of the task, report the completed step IDs, what was verified, any remaining uncertainty, the local phase commit ID or reason it is pending and the next useful step. Keep the report proportional to the work.
