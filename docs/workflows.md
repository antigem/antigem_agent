# Running bounded workflows

[CLI](cli.md) · [Design](05-tools.md) · [Policy](policy-guide.md) · [Offline tests](14-offline-testing.md)

Native is the default. A Linux Coding session can also accept a structured JSON plan or, in an explicitly enabled build, a restricted Rhai script. Both formats request tools through the same host. A workflow approval starts the interpreter. Each effect remains subject to its normal rules, exact arguments and approval.

## Select the surface

```sh
cargo build --release --locked --offline -p antigem-cli
cargo build --release --locked --offline -p antigem-cli --features rhai
antigem code PROFILE ROOT PRIVATE --workflows CONFIG
antigem resume PRIVATE ID PROFILE ROOT POLICY --workflows CONFIG
```

Start from a private copy of [workflows.json](../examples/workflows.json) outside the workspace, owned by the current user with mode 0600. The sample applies Hybrid to the model ID `fixture`. Replace it with the exact model ID from your selected profile. Each entry in `models` is a complete policy, with built-in defaults for omitted fields. An unmatched model uses `default`. Omitting the file keeps Native.

| Mode | Model-visible operations |
| --- | --- |
| `native` | Direct host tools as selected by the other settings |
| `code` | `execute_workflow` plus enabled user questions and essential discovery |
| `hybrid` | The same workflow and discovery surface plus names chosen under `direct` |

The host intersects `tools` with the registered capabilities. An empty intersection cannot run. `languages` accepts `structured` and `rhai`. The default CLI includes structured workflows. The additional `rhai` feature is required for scripts. To build without either front end, use `--no-default-features --features network,jobs,media,mcp`. Drop further optional features as needed. Remove `--workflows` to return to Native.

### Local and external calls

- The local registry supports `read_file`, `search` and `list_files`. Enable `writes` and add `apply_patch` or `restore_checkpoint` to allow proposals. A patch requires a fresh read revision and normal diff approval. A workflow cannot launch a process or start another workflow.
- With [MCP](mcp-client.md) configured, set `external` and name the permitted direct aliases or discovery operations. Remote effects require `writes` unless the host has classified the operation as a read. Every call still goes through the service gate. A generic call is also checked under the resolved alias. A workflow cannot choose an endpoint or inject credentials.
- With `forward_data` false, an external operation after any earlier tool result is refused. To enable this path explicitly, set it to true and review the exact outgoing arguments, connection and any mirrored headers before approving the step. The final model request is reviewed independently.
- A selector using `origin` equal to `workflow` can restrict nested actions. Existing `native` and `mcp` restrictions also apply to the corresponding underlying operations. The worker receives filtered values and has no direct filesystem, process, socket, environment or credential API.

## Structured operations

The [example](../examples/workflow-search.json) selects distinct Rust files from the results of a single text search. The tool argument is an object with `language` set to `structured`, a unique `workflow_id`, an array of `steps` and an `output` expression. Each binding is assigned once.

| Step | Required fields | Result |
| --- | --- | --- |
| `call` | `tool`, `args`, `as` | One approved result |
| `parallel` | `calls`, `as` | Array of read results in the original order. Each element of `calls` has `tool` and `args`. |
| `let` | `value`, `as` | One derived value |
| `require` | `value` | Continue only if the expression is true. Useful when two sources disagree. |

Set `op` to the step name. The first three operations accept an optional boolean expression under `when`. A skipped binding is unavailable. Other values are literals, arrays or objects. Use `{"$":"name","path":"/items/0"}` to select a prior value with an optional JSON pointer. An optional `pipe` array applies typed transforms in order. Each transform supplies `op` and the named arguments below.

| Transform | Arguments |
| --- | --- |
| `get` | `path` as a JSON pointer |
| `project` | `key` on each row |
| `filter` | `key` and literal `equals` |
| `suffix` | `key` and string `suffix` |
| `take` | Nonnegative `count` |
| `length`, `unique`, `sum` | Length of an array, object or string, stable scalar deduplication, or checked signed integer addition |
| `join` | String `separator` for an array of strings |
| `equals` | Literal `value` |

Unknown operations, repeated names and forward references stop validation. Missing fields and incompatible types stop evaluation. The host runs independent local read tasks within the read and memory ceilings. The same stateful external connection may serialize calls. A parallel batch cannot authorize a write.

## Restricted Rhai

Use `{"language":"rhai","workflow_id":"find-rust","source":"..."}` with the text of [workflow-search.rhai](../examples/workflow-search.rhai). Tool arguments use Rhai map syntax. Quote reserved field names such as `"new"` in a patch. `tool` is the host function. Rhai reserves `call` for another purpose.

```rhai
let hits = tool("search", #{text: "SessionId", limit: 30});
let rows = get(hits, "/matches");
let rust = suffix(rows, "path", ".rs");
return unique(project(rust, "path"));
```

Use `parallel([#{tool:"read_file", args:#{path:"a.rs"}}, #{tool:"read_file", args:#{path:"b.rs"}}])` for a read batch. Transformation functions take the input first. Use ordinary comparisons for equality and `require(condition)` for a guard. The supported language includes ordinary double-quoted strings, line comments, local variables, maps, arrays, integer and boolean operations, conditions, bounded loops and returns. Use `get` for data access. Arbitrary methods, indexing, interpolated strings, function declarations, closures, imports, dynamic evaluation, exception handling, printing and ambient standard-library packages are unavailable. The engine checks the whole syntax tree before dispatch. Errors contain a small code and a location when available. The host does not forward private runtime diagnostics.

The pinned interpreter runs on a dedicated worker. It communicates through bounded messages and sleeps while waiting for host calls. No service is launched for an unused interpreter and no compiled program or scope is retained between runs. See the Rhai documentation on [blocking work](https://rhai.rs/book/patterns/blocking.html) and [operation limits](https://rhai.rs/book/safety/max-operations.html).

## Limits and recovery

The [sample settings](../examples/workflows.json) show the default limits. Each workflow starts with at most 16 KiB of source, 1,024 syntax nodes, 100,000 operations, 30 calls, four concurrent reads, 60 seconds of active work and up to 60 seconds per approval. Intermediate values consume a cumulative 4 MiB allowance. The default output limit is 16 KiB. The host's [shared pool](16-memory-budget.md), native preview caps and approval deadlines may lower these values. Code, stack and interpreter scope allowances are charged separately. Use `stop` to cancel.

```sh
antigem sessions PRIVATE workflow ID WORKFLOW_ID
antigem sessions PRIVATE inspect ID
```

Inspect the workflow digest, step number, effect ID, argument digest, policy revision, decision, checkpoint and outcome. These receipts are separate from scripts and unfiltered tool bodies. Ordinary provider previews and approved session history have their own retention. An interrupted effect may have reached a file or remote service. Reconcile it with [session recovery](cli.md#save-and-reopen-a-session). A repeated workflow ID cannot run again, including after owner takeover. If work remains, inspect the prior results and author a new, reviewed plan containing only the remaining work. Re-read files before proposing another edit.

The [offline comparison](../examples/workflow-comparison.md) uses fixed programs and simulated model replies. It cannot establish how reliably an actual model will author valid workflows.

## Reproduce the comparison

On Linux, after a release simulator build, prepare three matched variants. A separate build directory keeps the default CLI intact.

```sh
mkdir -p target/p10-variants
for variant in native structured rhai
do
    features=network,jobs,media,mcp
    case "$variant" in
        structured) features="$features,workflow" ;;
        rhai) features="$features,rhai" ;;
    esac
    CARGO_TARGET_DIR="$PWD/target/optimized" cargo build --release --locked --offline -p antigem-cli --no-default-features --features "$features"
    cp target/optimized/release/antigem "target/p10-variants/$variant"
done
python3 -B sim/workflow_bench.py
```

The [observer](../sim/workflow_bench.py) samples 11 interleaved launches per CLI binary, then measures five rounds of scripted trials. It writes measurements to `target/workflow-bench.json`. Do not run another process that writes `target/sim/case.json` concurrently. The replay launch does not execute a workflow. Worker timing includes host calls. Hybrid uses the direct call for a simple read in both language configurations.
