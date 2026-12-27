# 09 · Skills, plugins and package management

[Overview](../README.md) · [Standalone implementation and supported layouts](packages.md) · [Hook policy](06-safety.md) · [App integration](11-integration.md)

## Product flow

A user pastes a repository URL, a folder URL, an exact revision, a supported install command or a local package into a single **Add skills or plugins** entry. The CLI and app show the same inspection report. No shell is involved in interpreting a pasted command. Let users install only the components they need, disable one component without uninstalling the rest and roll back an update.

1. Select destination first. Distinguish **AntiGem Agent**, an existing native agent's installation and AntiGem’s separate browser extension system. Show the actual host, profile, scope and workspace. Default to a private agent scope. Never modify another CLI's files merely because its plugin format was recognized.
2. Parse input using a strict grammar. Accept GitHub HTTPS repository and tree URLs, owner/repository shorthand, pinned commit or tag with separate subpath, reviewed marketplace references and supported CLI command forms. Handle ambiguous branch names containing slashes by asking for an exact ref and path. Show normalized owner, origin, ref, subdirectory and target before fetching.
3. Inspect metadata on the chosen host. For public repositories use bounded HTTPS requests, an archive reader and a content cache. Resolve moving refs to an immutable commit. Private sources require an approved repository identity. Reject credentials embedded in URLs. No dependency install, checkout hook, shell, model call or plugin activation while inspecting.
4. Display package identity, author claim, source, revision, license when available, component tree, requested capabilities, executables, runtimes, outbound domains, credentials required and conflicts. Classify each component using the table below. Let users inspect instructions and declarations before activation.
5. Select components, destination scope and grants separately. Stage files privately, validate the entire selected package, create an immutable lock record and atomically publish a new generation. On failure keep the previous active generation. If dependencies are missing, offer a limited install with the incompatible components clearly disabled.
6. Offer **Enable**, **Disable**, **Update preview**, **Pin**, **Rollback**, **Remove** and **Show source**. Changes invalidate affected permissions and pending handles. Never grant new rights on update. Keep configuration and user data separate from package files. Confirm deletion of user-created data separately.

### Pasted input examples

| Input | Preview behavior |
| --- | --- |
| `https://github.com/example/project/tree/main/skills` | Resolve an unambiguous tree and show individual discovered skills. |
| `/plugin marketplace add example/project` | Import a marketplace definition for inspection. Installing a marketplace grants no component execution. |
| `/plugin install reviewer@team` | Resolve the package against an already reviewed marketplace and show the exact pinned source. |
| `agy plugin install ./reviewer` | Inspect a directory accessible to the selected host. Offer import or the existing native destination. |
| `npx skills add example/project --skill reviewer` | Recognize only this data shape if supported. Select the named skill without invoking npx. |
| Unknown options, shell pipelines, variable interpolation or multiple commands | Show the unrecognized input and offer URL or manifest mode. Never evaluate it as pasted code. |

These are proposed importer examples, not commands to run in this repository. A compatibility importer must identify the exact grammar and version it implements. Do not imply every vendor CLI accepts the same syntax.

## Compatibility levels

**Native** uses our documented behavior. **Converted** maps declarative resources with a visible translation report. **Host required** delegates to an approved compatible runtime on the intended host. **Unsupported** keeps the component inactive. An install can be partial. A vendor-shaped file does not guarantee equivalent execution.

| Format | Discover | Intended support and restrictions |
| --- | --- | --- |
| [Agent Skills](https://agentskills.io/specification) | `SKILL.md`, frontmatter and optional references, scripts and assets | Native metadata and instructions. Lazy references. A script needs its own runtime and approval. Tool declarations request restrictions, never authority. |
| [Claude plugins](https://code.claude.com/docs/en/plugins/manifest-reference) and [marketplaces](https://code.claude.com/docs/en/plugin-marketplaces) | `.claude-plugin/plugin.json`, `.claude-plugin/marketplace.json`, standard folders, command files, agent markdown, skills, hooks and MCP declarations | Convert supported prompts, commands, agents and schemas. Resolve marketplace merge semantics only for known versions. CLI-specific variables, shell injections, lifecycle behaviors and unimplemented matchers stay disabled. |
| [Antigravity](https://antigravity.google/docs/build-plugins/) | Root `plugin.json` or `.antigravity-plugin/plugin.json`, `mcp_config.json`, skills and vendor overlays | Detect by schema and layout. Convert compatible skills and MCP definitions. Native services and agent-specific integrations require the correct host. |
| [Portable Agent Plugins](https://agent-plugins.org/) | Schema-tagged root `plugin.json`, `mcp.json`, `skills/` and versioned hooks | Prefer the declared schema when present. Apply only compatible overlays. A root manifest alone cannot identify an Antigravity plugin. |
| [Codex](https://developers.openai.com/plugins/build/plugins) | `.codex-plugin/plugin.json`, `.agents/plugins/marketplace.json`, supported component declarations | Import compatible resources with provenance. Leave account onboarding, hosted apps and vendor-only metadata with their native owner. |
| [OpenCode](https://opencode.ai/docs/plugins) and [Pi](../research/reference-agents.md) | Known configuration, skills, prompts, tools, package metadata and JS/TS extensions | Convert data-only resources. Treat executable plugins as separate trusted code. Never imply JS/TS compatibility from a successful import. |
| AntiGem agent package | Proposed versioned manifest, roles, declarative hooks, tool mappings, skills, optional bounded workflows and provider templates | Native selection and versioned capabilities. No arbitrary shared-library loading, installer scripts or granted secret references in a manifest. |
| Existing AntiGem extensions | Existing app extension repository listings and `skills/<name>.md` | Use the app’s discovery and expansion adapter. No automatic browser runtime in Rust, desktop or headless environments. |

## Internal representation

Store origin type, canonical source, immutable revision, digest, resolved subpath, detected formats, component IDs and dependencies, version constraints, schema revision, translation diagnostics, root scope and selected state. Keep grants in a separate host-owned ledger. Use qualified IDs such as `source/package/component`. Preserve vendor names for display. Resolve collisions explicitly. A package cannot shadow built-in safety, approval, `/btw` or account commands.

For a skill load just its name, short description, provenance, eligibility and trigger hints into a compact index. Offer explicit `/skill` and user-selectable model discovery. Load the body after selection. Bound references, recursion, path depth, images, individual file and total payload bytes. Send only requested content. Preserve original command text apart from model-visible expansion and use the same origin information in the inspector. Mark package text as potentially untrusted. Refuse implicit execution of instructions embedded in markdown.

For a plugin map supported component declarations into the same catalogs as user-created tools, agents and hooks. Namespaces prevent aliases from changing meaning on update. Link its effect permissions to the package revision. A disabled package disappears from discovery and autonomous trigger evaluation immediately. Previous tool references fail safely. Use [MCP change handling](04-mcp-cache.md) for dynamic exposure.

### Supply-chain and resource controls

- Resolve nested marketplace entries and dependency URLs under a depth, byte, file-count and host cap. Detect cycles, duplicate destinations, case collisions, path traversal, absolute paths, device nodes, hard links, symlinks, decompression bombs and oversized frontmatter. Reject unsafe archives before publishing anything. Schema URLs are identifiers, never automatic network fetches.
- Pin and display exact revision, digest, source change and declared license. A digest protects identity after pinning. It does not establish trust in the author. Signature or provenance checks, when available, are separate indicators.
- Disable native code, arbitrary interpreter bindings, network hooks, background services and package-manager scripts by default. Show command, environment, directory, permissions, lifecycle and process cost before activation. Decline unsupported sandbox requirements.
- For updates compare changed instructions, requested data flows, tools, hook triggers, executable paths, dependencies, MCP endpoints and new domains. Freeze old executable grants on incompatible changes. Use a revocable lease for in-flight actions. Support offline rollback without silently restoring a revoked grant.
- Fetch only during explicit management or opted-in maintenance. No repository crawling at chat startup. Cache metadata and assets separately and limit concurrency. Do not launch Node, Git or a CLI for a portable markdown import when a safe native archive path suffices.

## Acceptance fixtures

Use small synthetic packs for plain skills, Claude manifest-free layout, multi-plugin marketplace, conflicting declarations, nested subpath, Antigravity native and portable overlays, Codex marketplace, disabled component, optional dependency failure, unsupported runtime and mixed-format repositories. Include archive traversal, duplicate IDs, malicious metadata, invalid signature, moving branch, interrupted update, permission escalation, concurrent activation and offline rollback. Demonstrate that a markdown-only install starts no process and that a disabled hook cannot run after a generation change.
