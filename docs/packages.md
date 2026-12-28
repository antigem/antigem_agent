# Package and skill CLI

[Compatibility design](09-extensions.md) · [Terminal](cli.md) · [Offline checks](14-offline-testing.md#p11-package-checks)

The standalone importer reads data. It never invokes a pasted command, a package manager, a checkout hook or a vendor plugin. Keep the private directory separate from the source tree and any working project. Use an existing owner-only directory with mode 0700. The `packages` build feature can be omitted.

## Inspect a local example

From the repository root, set `PRIVATE` to the private directory and choose a profile ID. The example below uses `coding`. The ID must match the profile that will use the package. A workspace-scoped installation also needs `--workspace WORKSPACE_ID` immediately after the profile ID. The coding CLI prints that stable workspace ID on open.

```sh
antigem packages "$PRIVATE" coding inspect demo ./examples/demo-package
```

The [demo](../examples/demo-package/antigem-plugin.json) contains a review skill, a reference and a declarative hook. Inspect the reported origin, content digest, revision, signature status, capabilities, conflicts and compatible components. Local origins use a path digest to keep private paths out of persistent metadata. The local contents are copied to a private inactive cache. This step neither selects nor enables them.

The following commands assume an initially empty scope. Set `LOCK` to `review.digest` from inspection. Replace each generation number with the last generation returned by the CLI if you have existing packages. Concurrent changes cause a conflict and require a fresh review.

```sh
antigem packages "$PRIVATE" coding files demo "$LOCK"
antigem packages "$PRIVATE" coding source demo "$LOCK" skills/review/SKILL.md
printf '%s' '["skill:review","hook:confirm-edits"]' |
  antigem packages "$PRIVATE" coding install demo "$LOCK" 0
printf '%s' '{"permission":"text","references":["references/checklist.md"]}' |
  antigem packages "$PRIVATE" coding enable demo "$LOCK" skill:review 1
antigem packages "$PRIVATE" coding load demo/project-review/skill:review
antigem packages "$PRIVATE" coding load demo/project-review/skill:review references/checklist.md
printf '%s' '{"permission":"hook"}' |
  antigem packages "$PRIVATE" coding enable demo "$LOCK" hook:confirm-edits 2
antigem packages "$PRIVATE" coding show demo
```

The alias `demo`, package name `project-review` and component key `skill:review` form the qualified ID. Use `--packages profile` for that private profile or `--packages workspace` for the corresponding project scope. These are opt-in sources for a durable Linux Coding session.

```sh
antigem code PROFILE ROOT "$PRIVATE" --packages profile
antigem resume "$PRIVATE" SESSION PROFILE ROOT --packages profile
```

At the message prompt enter `/skill demo/project-review/skill:review Review the selected change`. Use `--reference references/checklist.md` immediately after the ID for a separately approved reference. The original input remains visible and the selected text appears in its own untrusted, user-role source. No reference is recursively expanded. Reserved names cannot replace `/btw`, approval or account controls.

To permit discovery, explicitly grant `{"permission":"text","discover":true}` and start the CLI with `--packages profile-discover` or `--packages workspace-discover`. Include the reference list again if needed. The model can propose `search_skills` and `load_skill`. The bounded index excludes private entries and bodies. The dispatcher checks the generation before load, execution and transfer. A disabled component cannot keep running through an old review. Reopen the session if the scope changed while waiting.

## Accepted source syntax

Use one string argument, a single line of standard input or the trusted terminal prompt. When pasting into a shell, quote the entire argument or use the prompt. The parser accepts only these v1 shapes.

| Input | Meaning |
| --- | --- |
| `./folder`, `/absolute/path`, `./bundle.zip` | Local directory, a single SKILL.md, ZIP, tar or gzip tar |
| `owner/repo`, `owner/repo@v1.0`, `https://github.com/owner/repo` | GitHub repo, optional tag or exact commit |
| `https://github.com/owner/repo/tree/main/skills` | Check the ref boundary before taking a subtree |
| `owner/repo --ref feature/one --path skills` | Explicit ref and path for an ambiguous branch |
| `/plugin marketplace add owner/repo` | Inspect an existing marketplace declaration |
| `/plugin install reviewer@team` | Resolve a previously approved entry under local alias `team` |
| `agy plugin install ./reviewer` | Read the given local package |
| `npx skills add owner/repo --skill reviewer` | Identify the named skill in `requested_selection` for review |

`parse` shows the normalized source. `inspect ALIAS` processes local data and returns a destination preview for remote inputs. Use `fetch ALIAS` with an interactive terminal to authorize the displayed HTTPS requests. A GitHub ref resolves to an immutable commit using the [commit API](https://docs.github.com/en/rest/commits/commits#get-a-commit). The client requests the [archive](https://docs.github.com/en/rest/repos/contents#download-a-repository-archive-tar) for that exact commit. Only a matching GitHub archive redirect can be followed. The separate `--identity LABEL` option enables a hidden repository-token prompt. Credentials only go to the reviewed API origin. Signed redirect queries stay out of the report. Each external marketplace destination needs its own review.

Use `--target agent` for ordinary private imports. The other target values are `native_agent` and `browser`. These show local inspection results only. The Rust CLI does not change another coding agent, an app extension or a browser. Recognition of install syntax makes no claim about the vendor CLI.

## What can be enabled

| Component | Grant and behavior |
| --- | --- |
| Skill, command, rule or prompt | `text`, optional `discover` and bounded `references`. Instructions never grant permission. |
| Reference or asset | `file`. Use `asset QUALIFIED_ID confirm` with redirected output. Binary assets are untrusted. |
| Declarative hook | `hook`. Native restricted actions are observe, ask, deny and redact for valid events. No policy grant or process launch is allowed. |
| HTTP MCP service or native single-tool mapping | `service` with separately reviewed `connect`, `exposure`, optional `bearer` and explicit [MCP grants](mcp-client.md). IDs and aliases are qualified by the revision. Connection trust and action approvals still apply. |
| Provider or structured workflow template | `template`. Use `template QUALIFIED_ID` to inspect or export a declarative template. Provider templates are preview-only. A workflow must pass the [normal workflow policy](workflows.md). |
| Marketplace entry | `marketplace`. Select and enable the individual `marketplace:NAME` key before resolving it. No blanket authorization of nested entries. |
| Role | Use `role` with an owner-defined `route` and [select the exact digest](delegation.md#select-context-or-services). A role supplies prose only. Model and tool hints do not change authority. |
| Scripts, installers, native binaries, vendor hooks, hosted apps or unsupported matchers | Inactive. Their presence grants no runtime, credential, process or network rights. |

For example, a portable service grant can specify `{"permission":"service","connect":"lazy","exposure":"portable","grants":{"tools":{"lookup":{"effect":"read"}}}}`. This does not grant other tools, resources or prompts. The terminal reviews the exact host separately. See [revocation](mcp-client.md#connection-and-visibility).

### Layouts and versions

- [Agent Skills](https://agentskills.io/specification) use `SKILL.md` with bounded YAML, a name and a description. The reader rejects duplicate keys, aliases, anchors and tags. It checks the containing folder for nested skills. The top-level directory name is not inferred from a downloaded archive's wrapper.
- [Claude manifests](https://code.claude.com/docs/en/plugins/manifest-reference) and [marketplaces](https://code.claude.com/docs/en/plugins/create-marketplace) support conventional markdown folders, manifest-free discovery, local subdirectories and declared GitHub sources. Explicit conflicting components fail. The reader handles additive paths and known inline object merges. Unsupported substitutions, matchers and runtime expansion stay inactive.
- [Portable Agent Plugins](https://agent-plugins.org/plugin-authors/manifest) recognize schema versions 1.0.0 and 1.1.0. The [MCP file](https://agent-plugins.org/plugin-authors/mcp-servers) must identify the same schema. Versioned hook declarations are reported without executing vendor runtimes. [Antigravity](https://antigravity.google/docs/build-plugins/) supports its declared v1 schema, vendor directory, skills and compatible HTTP declarations. An ambiguous root manifest cannot establish vendor identity.
- [Codex packaging](https://developers.openai.com/plugins/build/plugins) uses its compatibility directory or the portable layout. Reviewed marketplace subpaths are supported. [OpenCode](https://opencode.ai/docs/plugins) JSON and JSONC and the [Pi package layout](../research/reference-agents.md) yield compatible data components. JS and TS runtimes are excluded. Existing app-only extension formats require the app host.
- Native `antigem-plugin.json` uses `schema_version` 2, `name`, an optional semantic version and a list of `components` with `kind` and `path`. Dependencies use local package aliases, semantic version requirements and an optional flag. Version 1 path lists are normalized at inspection. Manifests cannot authorize themselves.

## Retention, updates and recovery

`list` shows the current generation and heads. Use `search QUERY` to inspect enabled text metadata. Continue with the alias and key from `after`. `files ALIAS LOCK`, `source ALIAS LOCK PATH` and `component ALIAS LOCK KEY` let the owner inspect the cached objects. Preview a candidate with `inspect` or `fetch`, then `diff ALIAS NEW_LOCK`. Check requested capabilities, domains, changed paths, old and new definitions, signer and license before selecting the new keys with `update ALIAS NEW_LOCK GENERATION`. A source or signer change additionally requires the literal argument `accept-origin`.

Use `disable ALIAS LOCK KEY GENERATION`, `pin ALIAS LOCK GENERATION` and `unpin ALIAS LOCK GENERATION` to control an installed package. Use `rollback ALIAS GENERATION` to select the previous available cached revision. Updates and rollback require fresh permissions. `quarantine ALIAS LOCK GENERATION` blocks a bad revision. `remove ALIAS LOCK GENERATION confirm` removes package revisions and their grants. User-created data has a separate `delete-user-data ALIAS confirm` action. Prior exports, transcripts and upstream copies have independent retention.

The archive limits are 16 MiB compressed, 32 MiB expanded, 512 entries, 16 path levels and 2 MiB per file. An additional ratio check limits expansion. Metadata documents are at most 64 KiB with 8 KiB of frontmatter. No symlinks, hard links, devices, path escapes or case-normalized collisions are permitted. The reader never expands the received paths on disk. File content is chunked and verified when read. The owner-supplied `--trusted-key` option takes a base64 Ed25519 public key for `antigem.signature.json`. The signature covers the domain-separated SHA-256 digest of the sorted file records excluding that signature file. See the [verification code](../packages/src/inspect/mod.rs) and [test](../packages/tests/registry.rs). An unpinned, self-declared signature does not establish author identity.
