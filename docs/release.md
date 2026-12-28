# Standalone Linux review · 0.1.0

[User guide](user-guide.md) · [Acceptance and workload map](releases/acceptance.md) · [PC handoff](../progress.md#p20-transfer) · [Dependency inventory](releases/third-party.md) · [Evidence log](../evidence.md#run-020c)

## Decision and scope

**Checkpoint only.** The owner stopped testing during the second traced stress run. The Linux x86_64 release gate remains incomplete. The final machine-readable record has not been generated. External release, distribution and publication are withheld. A successful review does not authorize access to any account, model, editor, marketplace or linked host.

The base revision is `4f9634301d69c22f5136d297ebaab20f9632a719` plus the P20 transfer checkpoint. Once verified, the generated review record will pin the exact input SHA-256, fixture revisions, individual binary digests and simulator digest. The release inputs include source files, build settings, both lockfiles, case data, verification scripts, examples, license and provider snapshot. The post-run evidence and handoff documents are outside this digest. A fresh review is required for a changed build, target, claim set or release.

### Build matrix

Use the workspace lockfile with edition 2024. The main workspace declares Rust 1.85, and the isolated SDK harness declares 1.88. The Linux reference uses a native C toolchain and linker for the bundled SQLite and native dependencies. A recent Linux kernel, a local Unix filesystem with working advisory locks and the relevant Linux workspace primitives are necessary for the corresponding operations. Check the executable's shared-library requirements before trying it on another distribution. The highest observed GLIBC symbol version describes this binary. The oldest working OS remains untested. All cases in the frozen scope target `x86_64-unknown-linux-gnu`.

| Candidate | Included | Excluded or conditional |
| --- | --- | --- |
| Lean | Offline profile editor, preview, codecs, replay, private SQLite and local administrative commands | No native API transport or Linux coding adapter |
| Default | Lean capabilities plus network, jobs, media, MCP, structured workflow, packages and agents | No Rhai, ACP agent, outbound ACP client or Agent MCP entry point |
| Full | Default plus Rhai, both ACP roles and Agent MCP | Installed applications, external executables, credentials and services need separate provisioning and authorization |

[Feature selections](../sim/release-scope.json) define the reviewed candidates. Use the [build commands](user-guide.md#choose-a-binary) and confirm `antigem --version`. A new local package inspection builds from the lockfile and stages only the inspected CLI executable under each `target/inspection/VARIANT` directory. These are private measurement copies. The two SDK packages, standalone simulator, controlled peers and test executables must stay outside the CLI. The independent embedded crate is a library target. No app, JNI layer, existing Go binary, external agent, model, vendor SDK, credential, user project or database is bundled.

### Inspected Linux binaries

| Build | Stripped ELF bytes | Registry versions compiled | Highest GLIBC symbol |
| --- | ---: | ---: | --- |
| Lean | 6,070,120 | 47 | 2.34 |
| Default | 20,504,200 | 102 | 2.39 |
| Full | 26,374,536 | 115 | 2.39 |

All three inspected artifacts reference `libc.so.6`, `libgcc_s.so.1` and `libm.so.6`. The full artifact also names `ld-linux-x86-64.so.2`. These are the observed Linux ELF dependencies. Each binary embeds its selected Rust libraries and bundled SQLite. The locally generated `target/inspection/packages.json` includes artifact hashes and the project crate selection. The default and full builds require different authorizations for optional entry points.

### Other targets and Android size

These are additional engineering observations outside the Linux review. No app was built or changed. The macOS x86_64 all-features CLI check and 39 engine, provider and store tests passed. Its 11,408,912-byte default release CLI passed replay, preview and private-store startup. Linux-specific entry points stayed unavailable. The Windows x86_64 GNU lean and default CLI variants linked with MinGW-w64 in a Linux cross-build. Both builds produced two warnings about unused inputs in the non-Unix storage path. Windows execution and private storage remain unavailable as release claims.

The Android feasibility runs used NDK 27.1.12297006, API 24, Rust 1.96.0 prebuilt standard libraries and a 16 KiB maximum-page-size linker setting. These are stripped file sizes. The [CLI probe](../sim/android-probe.sh) uses the release profile. The [Rust library probe](../sim/embedded-probe.sh) builds a lean Rust dylib with LTO off. The latter includes exported Rust code and is not an app-facing ABI.

| Android build target | Lean CLI bytes | Default CLI bytes | Rust dylib bytes |
| --- | ---: | ---: | ---: |
| ARMv7 | 4,124,364 | 7,731,908 | 5,483,776 |
| AArch64 | 5,526,128 | 10,987,216 | 7,384,552 |
| x86_64 | 5,937,848 | 12,148,888 | 7,682,296 |

All 36 inspected ELF load segments had at least 16,384-byte alignment. Both ARM dylibs exceeded the aspirational 5 MiB upper size target. A separate `CARGO_PROFILE_RELEASE_OPT_LEVEL=z` build with LTO still off measured 5,460,216 / 7,110,232 / 7,373,744 bytes in the same ABI order. Its 12 load segments retained the required alignment. Size optimization alone did not close the gap on either ARM target. The measurements cannot predict final APK size, installed footprint, actual page compatibility, managed allocations, battery use, startup time or behavior on a constrained phone. ARM32, ARM64 and the separate x86_64 distribution each need their own package and hardware review. Termux, chroot, server and linked operation remain [Rust contract evidence](hosts.md) only.

### Provider, model and account boundary

The [338-row catalog](../providers/catalog/index.tsv) is dated 2026-12-27. It has 327 partial mappings, nine blocked entries and two pending entries. Its inputs cover 328 shared, two v1-only and eight v2-only IDs. The [18-entry gateway list](../providers/catalog/plugins.tsv) separately records ten partial, five blocked and three pending. The [source ledger](../research/providers.md) and [attribution](../research/models-dev-LICENSE.txt) are pinned. No live models are certified.

The three built-in metadata shards are OpenAI `gpt-4.1-mini` for Responses, Anthropic `claude-sonnet-4-5` for Messages and Google `gemini-2.5-flash` for Gemini. These are request-building examples with unknown prices. An explicit manual model can use a compatible configured route, including an ID outside this inventory. Review the entire operation URL, account type, auth method, input and accepted features independently. No automatic model substitution.

| Protocol | Exercised surface | Evidence and exclusions |
| --- | --- | --- |
| Chat Completions, Responses, Messages, Gemini | Single JSON or supported event streams, text, tools and matching continuation rules | [Dialect fixtures](../sim/cases/dialects.json), [continuations](../sim/cases/continuations.json) and `route-http`. Limited to the [documented subsets](provider-guide.md). |
| Converse, Custom, Embeddings | JSON Converse, bounded custom text mappings, single-input numeric embedding | No Converse event-stream client. No embedding route as coding parent. Manual auth and routing only. |
| Image input, generation, editing | [Media fixture paths](media.md), normalized images, masks, receipts, recovery | Controlled bytes, scripted job and simulated cost. No production generation or price claim. |
| Rust command contract | [Wire v1](wire-v1.md), schema 12, [portable handoffs](portable.md) and [host service](hosts.md) | Named local handlers behind a trusted port. No Go operation registration or device transport claim. |
| ACP | v1, schema 1.26.1, independent SDK 5.10.0 | [Agent methods](acp-agent-v1.md) and [client methods](acp-client-v1.md). Standard and extension cases are separate. No v2 support. |
| MCP | 2026-07-28 and 2025-11-25 | [Client transport and cache](mcp-client.md) and [authenticated delegation](agent-mcp.md). No public Agent MCP listener. |
| Native adapters | Codex, Claude Code, OpenCode, Antigravity and DeepSeek Harness | [Five scripted contracts](native-adapters.md) for existing service owners. No vendor binary or subscription validation. |

The account review used the pinned metadata, route dispositions, authentication implementations and synthetic negative tests. Subscription-only and managed-sign-in paths remain unavailable or unconfirmed as listed. No CLI sign-in token can be repurposed as an API credential. Current provider terms, account eligibility, commercial rights, prices, storage policies, quality, limits and vendor drift require a separate authorized review before any external service claim. Nothing in the offline results changes a provider's access rules.

### Distribution checklist

- The original source uses [GPL-3.0-or-later](../LICENSE). Retain the [project grant](../README.md#license), Models.dev notice, [third-party inventory](releases/third-party.md), individual license files and applicable source notices with any future distribution review. The workspace includes a test-only JPEG encoder with inline IJG terms. This software is based in part on the work of the Independent JPEG Group. The CLI builds that include media use `jpeg-decoder`. The registry build inventory excludes the test encoder.
- The inventory records the Cargo license expression and locations of notices for each registry package version seen in the build, including compiler plugins and build dependencies. Build-time presence alone does not establish linkage. Inspect the embedded SQLite source, JPEG notices, ring and bundled cryptographic components, WebPKI root data, Unicode data, optional Rhai dependencies and Rust standard-library notices individually. Do not assume one workspace license covers them.
- The cached `rhai_codegen` procedural macro declares MIT or Apache-2.0 in its manifest and included no standalone notice file. Reconcile its attribution with the matching licensed source tree before packaging the optional interpreter. The inventory identifies this gap.
- Before any authorized public release, assemble and verify the complete corresponding source for that exact candidate. Include manifests, locked dependency sources, data provenance, patches, build configuration, build and install instructions and the applicable notices. Verify any manual notice gaps, acceptable distribution terms, provenance and packaging on the target. This internal inventory and a lockfile alone are insufficient for that purpose. No public package, signature, installer or warranty is supplied.

## Repeat the review

Use a clean workspace, the [user guide](user-guide.md) prerequisites and Python 3.11 or newer with assertions enabled. On Linux the independent observer also needs a private loopback-only environment with procfs, sysfs, permission to trace its own children and a compatible `strace`. Keep private files outside the checkout. Use an isolated account with no service credentials. Prepare dependencies before disconnecting. For the historical comparison also prepare the packages locked at `d6d2e34`. Nothing in the offline runner fetches dependencies.

```sh
cargo fetch --locked
cargo fetch --locked --manifest-path sim/acp-compat/Cargo.toml
```

Also prepare the historical source in the disposable directory shown below and run `cargo fetch --locked --manifest-path target/rollback/old/Cargo.toml` before disconnecting. If already extracted, skip the extraction step below. After preparation, use locked offline commands. Separate the feature checks from the package inspection. A new release requires repeating the relevant terminal and integration checks in the [offline guide](14-offline-testing.md).

```sh
cargo fmt --all --check
cargo fmt --manifest-path sim/acp-compat/Cargo.toml --check
cargo check --workspace --all-targets --locked --offline
cargo check --workspace --all-targets --all-features --locked --offline
cargo test --workspace --locked --offline
cargo test --workspace --all-features --locked --offline
cargo clippy --workspace --all-targets --locked --offline -- -D warnings
cargo clippy --workspace --all-targets --all-features --locked --offline -- -D warnings
RUSTDOCFLAGS="-D warnings" cargo doc --workspace --all-features --no-deps --locked --offline
cargo test --workspace --doc --all-features --locked --offline
```

Use the debug CLI matching each harness. Run these sequentially on Linux with only the local test peers. The feature-specific instructions in the [offline guide](14-offline-testing.md) include additional negative and interrupted cases.

```sh
cargo build -p antigem-cli --features acp-agent --locked --offline
CARGO_TARGET_DIR="$PWD/target/acp-compat" cargo build --manifest-path sim/acp-compat/Cargo.toml --locked --offline
env -i target/acp-compat/debug/antigem-acp-compat debug
python3 -B sim/acp_terminal.py
cargo build -p antigem-cli --features agent-mcp,acp-client,acp-agent --locked --offline
python3 -B sim/agent_mcp_terminal.py
python3 -B sim/picker_terminal.py
python3 -B sim/thread_terminal.py
python3 -B sim/hosts_terminal.py
cargo build --workspace --offline --locked
for name in terminal credential jobs media_terminal side_terminal mcp_terminal workflow_terminal workflow_mcp packages_terminal agents_terminal agents_credentials agents_services agents_interruption
do
    python3 -B "sim/$name.py" || exit 1
done
cargo build -p antigem-cli --features rhai --locked --offline
python3 -B sim/agents_services.py --rhai
python3 -B sim/workflow_terminal.py --rhai
```

Use an empty, disposable `target/rollback/old` and local checkpoint objects for the cross-version exercise. Never use real user data for this fixture. The comparison build has its own output directory. The [fixture](../sim/rollback.py) first asks the previous CLI to create a synthetic schema-9 store.

```sh
mkdir -p target/rollback/old
git archive --format=tar d6d2e34 | tar -x -C target/rollback/old
CARGO_TARGET_DIR="$PWD/target/rollback/build" cargo build --manifest-path target/rollback/old/Cargo.toml --locked --offline -p antigem-cli --no-default-features
python3 -B sim/package_review.py
python3 -B sim/rollback.py
for name in baseline permissions catalog protocol_faults packages_example packages_archives
do
    python3 -B "sim/$name.py" || exit 1
done
python3 -B sim/release_costs.py
python3 -B sim/feature_costs.py
```

The [package inspector](../sim/package_review.py) uses Cargo's compiled artifact records and `readelf`. It validates the reported feature set, excludes simulator and SDK dependencies, checks for test helper markers and records hashes and dynamic library requirements. The launch and idle comparison takes at least 30 minutes. The separate feature comparison builds cumulative variants in a measurement directory. It also prepares the three variants needed by the workflow comparison.

Build and run the optimized simulator. Keep the independent trace separate from the final timing run. Running another selector of the same name overwrites that local report.

```sh
cargo build --release --offline --locked -p antigem-sim
python3 -B sim/network_audit.py
cargo sim phase P20
cargo sim all
cargo sim release
python3 -B sim/summary.py
python3 -B sim/release_record.py
```

- `cargo sim release` is the self-contained offline fixture gate. It checks the [frozen scope](../sim/release-scope.json), runs normal cases then the separate stress profile, and rejects missing, duplicated, changed or skipped fixtures, failed cleanup, reported external attempts, real charges and incomplete assertions. A new run replaces the previous status with an incomplete marker before executing. Keep the report under `target/sim/release.json` with its `release-summary.json`. A measured review needs every applicable step above. Never count an absent measurement as a pass.
- [Network audit](../sim/network_audit.py) is an additional Linux check. It launches only the local simulator and follows its children in a loopback-only guest. It checks socket destinations against observed local endpoints and discards the private trace. A host without this isolation cannot reuse the resulting assertion. Synthetic charge counters have different units by scenario. Zero real spend here follows from no outside service access and no billing account in the harness.
- [Record generator](../sim/release_record.py) cross-checks fresh artifact hashes, source fingerprint, fixture schedules, coverage, CLI launches, B11 trials, rollback and the independent network witness. Its outputs are `target/sim/review.json` and `target/sim/third-party.md`. Inspect those before retaining a target-specific record. Keep raw reports local. Additional [MCP](../sim/mcp_bench.py) and [workflow](../sim/workflow_bench.py) samplers use `target/sim/case.json` and must run one at a time.
- Recheck scope on every optional-feature or target change. A security failure, unaccounted effect, unresolved data-integrity issue, unexplained cost or unsupported claim blocks the affected release. Disable the affected entry point while preserving safe local controls.

## Interruption and rollback

Follow [owner recovery](user-guide.md#recover-a-conversation) before any downgrade. Keep a closed, complete private backup and its matching executable. If the compatible client reports unresolved work, preserve the original session and independently check actual file, job, model and host outcomes. A user-visible terminal reply can be lost after an action commits.

Use the current compatible CLI to produce a protected text transcript and, if required, the more sensitive event export. Verify exit status and the text footer. Keep attachments and checkpoints in the protected store. Use a different directory for the older client's compatible backup. Never edit `user_version`, reverse an upgrade on the live file, share its WAL or copy a queue into another authority. Older backups may omit successful work. Check outstanding submissions and avoid repeating anything whose status is unknown. Turn off optional services individually using the [control table](user-guide.md#optional-features-and-how-to-turn-them-off).
