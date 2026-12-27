# Worked examples

[Overview](../README.md) · [Control model](../docs/02-control.md)

These are **proposed contracts**, not loadable files, completed software, actual measurements or live credentials. Names and numbers are synthetic. The point is to fix expected behavior before choosing a configuration format. UI and CLI must resolve the same choices.

## 1. A coding profile with a custom API

```toml
schema = 1
profile = "project-coder"
revision = 7
host = "desktop-local"
workspace = "demo"
provider = "company-gateway"
model = "example-coder-v3"

[provider_instance.company-gateway]
dialect = "chat-completions"
endpoint = "https://models.example.invalid/v1/chat/completions"
auth = "bearer"
credential_ref = "vault:company-gateway/chat"
redirects = "deny"
body_mode = "strict"

[provider_instance.company-gateway.recovery]
mode = "safe_automatic"
max_retries = 1
connect_timeout_ms = 5000
headers_timeout_ms = 30000
first_event_timeout_ms = 30000
stream_idle_timeout_ms = 45000
overall_timeout_ms = 240000

[provider_instance.company-gateway.headers]
X-Project = "demo"
X-Client-Name = "AntiGem Agent"

[[provider_instance.company-gateway.overlays]]
op = "add"
path = "/vendor_options"
value = { quality = "balanced" }

[prompt]
base = "replace"
text = "Make small changes. Explain what you changed."
personal = false
project_files = ["AGENTS.md"]
environment = false
auto_skills = false
server_instructions = false
preview = "first_and_changes"

[tools]
mode = "native"
exposure = "allowlist"
direct = ["workspace.read_file", "workspace.search", "workspace.apply_patch"]
deferred = ["notes.list"]
workflow = false
aliases = { "workspace.read_file" = "read_file" }

[policy]
reads = "within_granted_roots"
writes = "ask"
shell = "deny"
external_transfers = "ask"
network_tools = "deny"
private_paths = [".env*", "private/**"]
external_agents = "ask"
cross_provider = "ask"

[memory]
mode = "suggest"
scope = "project"
max_index_tokens = 800
history_sync = false
background_extraction = false

[budget]
max_turn_requests = 8
max_tree_requests = 16
max_tree_usd = "1.00"
unknown_cost = "ask"
max_children_active = 2
max_depth = 1

[trace]
capture = "manifest"
sensitive_content = "exclude"
```

**Expected behavior**. The chosen system text replaces the default. The project instruction file remains included because its switch is independent. Only three direct tools plus any required discovery operations are advertised. Notes is available only if a separately approved connection supplies it. Ask before sharing data with the configured API, independently of local project reads. The profile blocks model-initiated arbitrary HTTP requests. A patch requires review. This example denies shell access, a stricter override than the new profile’s default confirmation rule.

This profile allows one extra safe attempt within four minutes total. The overall deadline can end an attempt earlier than its inherited five-minute limit. For slower models see the [extended reasoning example](../docs/15-api-recovery.md#example-of-a-custom-policy).

**Blank variant**. Start a fresh request, omit the base, clear project sources, disable memory, history, tool exposure, expansions and all auxiliary jobs. Given the input “Name one primary color”, an example prepared request is:

```http
POST /v1/chat/completions HTTP/1.1
Host: models.example.invalid
Authorization: Bearer [redacted]
Content-Type: application/json
X-Project: demo
X-Client-Name: AntiGem Agent

{"model":"example-coder-v3","messages":[{"role":"user","content":"Name one primary color"}],"stream":true,"vendor_options":{"quality":"balanced"}}
```

This is a sanitized application-level illustration. A real transport can add framing. There is no system item, tool schema, memory prefix, time stamp, prior message, workspace path or extra title request. If the selected route requires a system instruction, strict mode stops before sending and identifies the conflict.

## 2. The user decides which subagent runs and when

```toml
[delegation]
automatic = "matching_rules_only"
implicit_fallback = false
missing_target = "ask"

[roles.explorer]
trigger = "manual_or_model_request"
approval = "ask_each_time"
selection = "allowed_pool"
targets = ["gateway-a/fast", "gateway-b/small"]
workspace = "read_only"
context = "task_and_selected_files"
max_requests = 3
max_children = 0
memory = "off"

[roles.reviewer]
trigger = "user_confirmed_review"
selection = "pinned"
target = "native-code-review/profile-2"
model = "review-model-exact"
workspace = "read_only"
context = "approved_diff"
on_unavailable = "stop"

[roles.artist]
trigger = "explicit_image_request"
selection = "pinned"
target = "images/account-personal"
model = "example-image-v1"
operation = "image_edit"
approval = "ask_each_time"
```

The target aliases refer to stable binding IDs. Model suggestions are advisory. With a $1.00 task cap and $0.35 already spent, an Explorer reservation of $0.40 leaves $0.25. A concurrent request requiring $0.30 cannot start. An unused reservation is released after reconciliation. If a reviewer’s CLI cannot prove its requested model or enforce read-only access, the pin fails with a reason. A different target needs a new decision.

## 3. A denial, a rewrite and a changed file

**Original proposal**. An assistant asks the shell to remove an empty path. The hard check rejects it and returns a scoped explanation such as “The deletion target is empty. List the generated files and request removal of specific paths.” No command executes. The rejected request cannot be made safe by a hook that hides the target.

**A separate proposal**. The user has a rule to prefer recoverable trash for files under `build/tmp`. The assistant requests removal of a concrete generated file. A declared pre-tool rule proposes a typed trash operation. Resolve the path again and show the original request, final effect, affected file, destination and revision. The user approves only that exact change.

**Race**. The file is replaced before dispatch. The revision check fails. Discard the approval, rescan and show the new state. A user can decline. The trace records rejection, rewrite and conflict without saving private file contents.

Example policy expressed as records:

| Match | Condition | Action | Negative example |
| --- | --- | --- | --- |
| File read | Path classified private | Deny before reading | Search and diff cannot supply the same contents |
| Command | Destructive target empty or unknowable | Deny with correction | A preceding allowed command does not remove the denial |
| Generated cleanup | Exact eligible file and new recoverable operation | Show proposed transformation, ask | A symlink to another root fails |
| After file write | Formatter selected, hook grant valid | Propose a second bounded write | A missing executable leaves the original change recorded |

## 4. Request and event trace

A synthetic inspector view in detailed capture mode might show this sequence. Each row links to a redacted object or explanation. Session history does not need to retain each character event.

| Sequence | Record | Observable result |
| ---: | --- | --- |
| 100 | Turn accepted | Delivery `d7`, configuration 7, account A, root task R |
| 101 | Request prepared | Attempt 1, project file included, secret fragment excluded, three direct schemas |
| 102 | Provider receipt | Response `p1`, cached input unknown |
| 103 | Call proposed | `c1` read granted file, preflight passed |
| 104 | Effect finished | 62 KiB inspected locally, 3 KiB excerpt returned, sensitive assignment masked |
| 105 | Request prepared | Attempt 2 adds result for `c1`, unchanged eligible prefix, no promise of a cache hit |
| 106 | Approval pending | `c2` proposes one patch to the previously read revision |
| 107 | Decision recorded | User approved once for root and revision |
| 108 | Effect started | Stored intent and checkpoint reference |
| 109 | Needs review | Process died before success was recorded |

On restart inspect the actual target under the user's grant. A matching post-image is evidence the desired state exists. Distinguish confirmed ownership from an identical independent edit. Keep unknown work unresolved where authorship matters. Do not apply the patch again automatically. Only after reconciliation may the agent continue with a valid result.

## 5. Add a server during a long chat

Suppose a model can use local search and the first prefix contains only permanent descriptors. While it is streaming, add Notes and remove Deploy. The engine increments its local authority generation, closes revoked access first, replaces the metadata index and exposes an authorized change at the next valid boundary. The first prefix does not contain a new server count or timestamp. A stale Deploy handle fails immediately. A provider without deferred search may require new top-level tools and a cache miss. Compare the changed segment and reported cache tokens in the inspector.

## 6. Ask privately, remember deliberately

The user asks `/btw which file are we changing?` during a patch approval. A snapshot includes the last complete call group, excludes the pending patch and cannot see the live file. The side model answers from that evidence or says it lacks enough context. Its output does not approve, unblock or annotate the task. The user can explicitly send a selection to the main thread.

Later the user says “Remember that examples are generated from templates.” In Suggest mode, display a project-scoped proposal linked to the user turn. Approving creates a searchable topic. In an unrelated project there is no matching topic. Deleting it invalidates recalls and future summaries in its scope.

## 7. Import a mixed marketplace

A repository supplies a review skill, role, external command hook, JavaScript extension and MCP server. Show all five. The user selects the skill and role. The skill body loads on demand. The role receives no rights until it resolves a permitted model. No JavaScript executes, server starts or hook runs. A later repository update replaces the MCP origin. Keep it disabled and require independent review even if the previously enabled skill update is accepted.
