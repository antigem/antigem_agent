use super::*;
use ComponentKind as K;
use Format as F;
use Level as L;

fn text(v: &Value, k: &str, limit: usize) -> Result<Option<String>> {
    v.get(k)
        .map(|value| {
            value
                .as_str()
                .filter(|s| s.len() <= limit && !s.chars().any(|c| c.is_control() && c != '\n'))
                .map(str::to_owned)
                .ok_or(Error::InvalidMessage)
        })
        .transpose()
}
fn names(v: &Value) -> Result<Vec<String>> {
    match v {
        Value::String(s) => Ok(vec![s.clone()]),
        Value::Array(a) if a.len() <= 128 => a
            .iter()
            .map(|s| s.as_str().map(str::to_owned).ok_or(Error::InvalidMessage))
            .collect(),
        _ => Err(Error::InvalidMessage),
    }
}
fn portable(value: &Value) -> Result<&str> {
    let schema = value["$schema"].as_str().ok_or(Error::Unsupported)?;
    let version = schema
        .strip_prefix("https://agent-plugins.org/schemas/")
        .and_then(|s| s.strip_suffix("/plugin.schema.json"))
        .ok_or(Error::Unsupported)?;
    if !matches!(version, "1.0.0" | "1.1.0") {
        return Err(Error::IncompatibleVersion);
    }
    let name = value["name"].as_str().ok_or(Error::InvalidId)?;
    if name.len() > 64
        || !identifier(name)
        || name.contains("--")
        || name.starts_with('-')
        || name.ends_with('-')
        || !name
            .bytes()
            .all(|v| v.is_ascii_lowercase() || v.is_ascii_digit() || matches!(v, b'-' | b'.'))
    {
        return Err(Error::InvalidId);
    }
    for (k, v) in value.as_object().ok_or(Error::InvalidMessage)? {
        match k.as_str() {
            "$schema" | "name" | "version" | "displayName" | "description" | "homepage"
            | "repository" | "license" | "privacyPolicyUrl" | "termsOfServiceUrl"
                if v.is_string() => {}
            "keywords" if v.is_array() => {
                names(v)?;
            }
            "author"
                if v.as_object().is_some_and(|o| {
                    o.iter().all(|(k, v)| {
                        matches!(k.as_str(), "name" | "email" | "url") && v.is_string()
                    })
                }) => {}
            "extensions" if v.is_object() => {}
            _ => return Err(Error::IncompatibleVersion),
        }
    }
    Ok(version)
}
fn dependencies(value: &Value) -> Result<Vec<Dependency>> {
    let Some(list) = value.get("dependencies") else {
        return Ok(vec![]);
    };
    let deps: Vec<Dependency> =
        serde_json::from_value(list.clone()).map_err(|_| Error::InvalidMessage)?;
    let mut seen = BTreeSet::new();
    for d in &deps {
        if !seen.insert(&d.package)
            || d.version.len() > 128
            || semver::VersionReq::parse(&d.version).is_err()
        {
            return Err(Error::InvalidMessage);
        }
    }
    if deps.len() > 32 {
        return Err(Error::TooLarge);
    }
    Ok(deps)
}
fn stem(path: &str) -> Result<String> {
    let part = Path::new(path)
        .file_stem()
        .and_then(|v| v.to_str())
        .ok_or(Error::InvalidId)?;
    if !identifier(part) {
        return Err(Error::InvalidId);
    }
    Ok(part.into())
}
fn short(v: &str) -> String {
    v.chars().take(512).collect()
}

impl Inspector<'_> {
    pub(super) fn charge(&mut self, value: &impl Serialize) -> Result<()> {
        let len = bounded_json(value, MAX_DOCUMENT)?.len();
        self.remaining = self.remaining.checked_sub(len).ok_or(Error::Budget)?;
        Ok(())
    }
    pub(super) fn json(&mut self, path: &str) -> Result<Value> {
        let text = self.stage.document(path, self.guard)?;
        let value = antigem_providers::json::parse(text.as_bytes())?;
        if !value.is_object() {
            return Err(Error::InvalidMessage);
        }
        Ok(value)
    }
    fn report_item(&mut self, mut c: Component) -> Result<()> {
        if self.report.components.len() >= MAX_COMPONENTS
            || c.description.len() > 4096
            || c.requested.len() > 64
        {
            return Err(Error::TooLarge);
        }
        for field in [&c.path, &c.name, &c.description] {
            self.guard.require_clean(field)?;
        }
        if !identifier(&c.name) || !crate::source::valid_path(&c.path) {
            return Err(Error::InvalidId);
        }
        if matches!(
            normalized(&c.name).as_str(),
            "btw"
                | "approve"
                | "deny"
                | "account"
                | "stop"
                | "send"
                | "auth"
                | "skill"
                | "mcp"
                | "execute_workflow"
                | "run_process"
        ) {
            c.level = L::Unsupported;
            c.warnings.push("Reserved host command".into());
        }
        if self.report.header.target != Target::Agent {
            c.level = L::HostRequired
        }
        if !c.available() {
            c.warnings.push("Not eligible for this runtime".into())
        }
        let id = format!(
            "{}:{}",
            serde_json::to_value(c.kind).unwrap().as_str().unwrap(),
            normalized(&c.name)
        );
        c.id = id.clone();
        self.charge(&c)?;
        self.report.header.formats.insert(c.format);
        if let Some(previous) = self.report.components.get(&id) {
            if previous.path == c.path
                && previous.digest == c.digest
                && previous.definition == c.definition
            {
                return Ok(());
            }
            self.report
                .header
                .conflicts
                .push(format!("{id} has multiple definitions"));
        } else {
            self.report.components.insert(id, c);
        }
        Ok(())
    }
    fn component(&self, path: &str, kind: K, name: &str, level: L, format: F) -> Result<Component> {
        Ok(Component {
            id: String::new(),
            name: name.into(),
            kind,
            description: String::new(),
            level,
            format,
            path: path.into(),
            digest: self
                .stage
                .files
                .get(path)
                .ok_or(Error::Unavailable)?
                .digest
                .clone(),
            requested: vec![],
            domains: BTreeSet::new(),
            credentials: BTreeSet::new(),
            runtime: None,
            warnings: vec![],
            dependencies: vec![],
            definition: None,
        })
    }
    fn markdown(&mut self, path: &str, kind: K, format: F) -> Result<()> {
        let raw = self.stage.document(path, self.guard)?;
        let (meta, body) = crate::frontmatter::parse(&raw, kind == K::Skill)?;
        let (name, description) = if kind == K::Skill {
            crate::frontmatter::skill(&meta, path)?
        } else {
            (
                text(&meta, "name", 128)?.unwrap_or(stem(path)?),
                text(&meta, "description", 2048)?
                    .unwrap_or_else(|| short(body.lines().next().unwrap_or(""))),
            )
        };
        let level = if kind == K::Role || format == F::AppExtension {
            L::HostRequired
        } else if matches!(kind, K::Skill) || format == F::AntiGem {
            L::Native
        } else {
            L::Converted
        };
        let mut c = self.component(path, kind, &name, level, format)?;
        c.description = description;
        if self.report.header.name == "package" && kind == K::Skill {
            self.report.header.name = name.clone()
        }
        c.requested.push("instructions".into());
        if kind == K::Role {
            c.requested.push("model_route".into());
            c.warnings
                .push("Requires an explicit role binding before use".into())
        }
        for key in ["allowed-tools", "tools", "capabilities"] {
            if let Some(value) = meta.get(key) {
                for item in names(value)? {
                    c.requested.push(format!("requested {item}"))
                }
            }
        }
        if let Some(v) = meta.get("model") {
            c.requested
                .push(format!("model hint {}", v.as_str().ok_or(Error::Protocol)?));
        }
        if meta.get("hooks").is_some()
            || body.contains("\u{21}\u{60}")
            || body.contains("\u{24}{")
            || body.lines().any(|l| l.trim_start().starts_with("! "))
        {
            c.level = L::Unsupported;
            c.warnings
                .push("Contains runtime expansion or inline hooks".into())
        }
        if kind == K::Skill && self.report.header.license.is_none() {
            self.report.header.license = text(&meta, "license", 256)?
        }
        c.definition = Some(meta);
        self.report_item(c)
    }
    fn runtime(&mut self, path: &str, category: &str, format: F) -> Result<()> {
        let suffix = hash(format!("{path}:{category}"));
        let mut c = self.component(
            path,
            K::Runtime,
            &format!("runtime-{}", &suffix[..16]),
            L::HostRequired,
            format,
        )?;
        c.description = short(path);
        c.runtime = Some(category.to_owned());
        c.requested.push("execute".into());
        self.report_item(c)
    }
    fn refer(&mut self, path: &str, kind: K, format: F) -> Result<()> {
        let key = relative(path)?;
        let found = self
            .stage
            .files
            .keys()
            .any(|p| p == &key || p.starts_with(&format!("{key}/")));
        if !found {
            self.report
                .header
                .warnings
                .push(format!("Missing optional component {key}"));
            return Ok(());
        }
        if let Some((prior, _)) = self.referenced.insert(key.clone(), (kind, format)) {
            if kind != prior {
                self.report
                    .header
                    .conflicts
                    .push(format!("Conflicting component types for {key}"))
            }
        }
        Ok(())
    }

    fn metadata(&mut self, v: &Value, format: F) -> Result<()> {
        self.report.header.formats.insert(format);
        let header = &mut self.report.header;
        if let Some(name) = text(v, "name", 128)? {
            if !identifier(&name) {
                return Err(Error::InvalidId);
            }
            if header.name != "package" && header.name != name {
                header.conflicts.push("Manifest names disagree".into())
            } else {
                header.name = name
            }
        } else if matches!(
            format,
            F::AntiGem | F::Portable | F::Antigravity | F::Codex | F::Claude
        ) {
            return Err(Error::InvalidMessage);
        }
        header.version = header.version.take().or(text(v, "version", 128)?);
        header.license = text(v, "license", 256)?.or(header.license.take());
        header.author = header.author.take().or(if v["author"].is_object() {
            text(&v["author"], "name", 256)?
        } else {
            text(v, "author", 256)?
        });
        if format == F::AntiGem {
            if !matches!(v["schema_version"].as_u64(), Some(1 | 2)) {
                return Err(Error::IncompatibleVersion);
            }
            header.dependencies = dependencies(v)?;
            if let Some(version) = header.version.as_ref() {
                semver::Version::parse(version).map_err(|_| Error::InvalidMessage)?;
            }
            if let Some(components) = v.get("components") {
                for item in components.as_array().ok_or(Error::InvalidMessage)? {
                    let path = item["path"].as_str().ok_or(Error::InvalidMessage)?;
                    let kind =
                        serde_json::from_value::<K>(item["kind"].clone()).unwrap_or(K::Runtime);
                    self.refer(path, kind, format)?;
                }
            }
        }
        for (name, kind) in [
            ("skills", K::Skill),
            ("agents", K::Role),
            ("commands", K::Command),
            ("rules", K::Rule),
            ("prompts", K::Prompt),
        ] {
            if let Some(paths) = v.get(name) {
                if paths.is_object() {
                    self.report.header.warnings.push(format!(
                        "Inline {name} excluded. Only reviewed local markdown paths are supported."
                    ));
                    continue;
                }
                for path in names(paths)? {
                    self.refer(&path, kind, format)?
                }
            }
        }
        Ok(())
    }

    fn servers(&mut self, path: &str, servers: &Value, format: F, portable: bool) -> Result<()> {
        let Some(rows) = servers.as_object() else {
            self.report
                .header
                .warnings
                .push(format!("Invalid MCP declaration in {path}"));
            return Ok(());
        };
        if rows.len() > 64 {
            return Err(Error::TooLarge);
        }
        for (name, spec) in rows {
            if !identifier(name) {
                return Err(Error::InvalidId);
            }
            let mut c = self.component(path, K::Mcp, name, L::Unsupported, format)?;
            c.requested.push("external service".into());
            let transport = spec["type"].as_str();
            let url = spec["url"].as_str().or_else(|| spec["serverUrl"].as_str());
            if let Some(variables) = spec["variables"].as_object() {
                c.credentials.extend(variables.keys().cloned());
            }
            if let Some(env) = spec["env"].as_object() {
                c.credentials.extend(env.keys().cloned());
            }
            if spec.get("command").is_some() || transport == Some("stdio") {
                c.level = L::HostRequired;
                c.runtime = Some("stdio".into());
                c.requested.push("process".into());
                c.description = "Local executable requires a separate owner-pinned program".into();
            } else if let Some(url) = url {
                if let Ok(uri) = antigem_providers::plan::destination(url) {
                    c.domains
                        .insert(uri.host().ok_or(Error::Protocol)?.to_owned());
                    let eligible = if portable {
                        transport == Some("streamable-http")
                    } else {
                        matches!(
                            transport,
                            None | Some("http" | "streamable-http" | "remote")
                        )
                    };
                    if eligible
                        && spec.as_object().is_some_and(|fields| {
                            fields.keys().all(|k| {
                                matches!(
                                    k.as_str(),
                                    "type"
                                        | "url"
                                        | "serverUrl"
                                        | "description"
                                        | "extensions"
                                        | "enabled"
                                )
                            })
                        })
                        && spec["enabled"] != false
                        && !(spec.get("url").is_some() && spec.get("serverUrl").is_some())
                    {
                        let server:Server=serde_json::from_value(json!({"id":format!("import-{}",&hash(name)[..16]),"label":name,"endpoint":{"kind":"http","url":url},"connect":"disabled","exposure":"portable"})).map_err(|_|Error::InvalidMessage)?;
                        server.validate(self.guard)?;
                        c.definition = Some(json!(server));
                        c.level = L::Converted;
                    }
                }
                if spec.get("oauth").is_some() || spec.get("headers").is_some() {
                    c.credentials.insert("host authentication".into());
                }
            }
            if !c.available() {
                c.warnings.push("Review the original source. No command, credentials or variables are imported.".into())
            }
            self.report_item(c)?;
        }
        Ok(())
    }
    fn external_hooks(&mut self, path: &str, format: F, data: &Value) -> Result<()> {
        let mut c = self.component(
            path,
            K::Hook,
            &format!("lifecycle-{}", &hash(path)[..12]),
            L::HostRequired,
            format,
        )?;
        c.requested.push("external hooks".into());
        c.runtime = Some("vendor lifecycle".into());
        if let Some(events) = data["hooks"].as_object() {
            c.requested.extend(events.keys().map(|s| short(s)))
        }
        self.report_item(c)
    }
    fn native(&mut self, path: &str, kind: K) -> Result<()> {
        let d = self.json(path)?;
        let name = text(&d, "name", 100)?.unwrap_or(stem(path)?);
        let mut c = self.component(path, kind, &name, L::Native, F::AntiGem)?;
        c.description = text(&d, "description", 2048)?.unwrap_or_default();
        c.dependencies = dependencies(&d)?;
        let payload = d.get("definition").unwrap_or(&d);
        self.guard.validate_json(payload)?;
        let validated = match kind {
            K::Hook => {
                let hook: Hook =
                    serde_json::from_value(payload.clone()).map_err(|_| Error::Unsupported)?;
                if !matches!(
                    hook.action,
                    Action::Observe | Action::Deny | Action::Ask | Action::Redact { .. }
                ) || hook.optional
                {
                    c.level = L::Unsupported;
                } else {
                    Policy {
                        hooks: vec![hook],
                        ..Default::default()
                    }
                    .validate(self.guard)?;
                }
                c.requested.push("declarative hook".into());
                payload.clone()
            }
            K::Mcp | K::Tool => {
                let mut server: Server =
                    serde_json::from_value(payload.clone()).map_err(|_| Error::InvalidMessage)?;
                server.validate(self.guard)?;
                if let antigem_mcp::Endpoint::Http {
                    url,
                    private_network: false,
                    ..
                } = &server.endpoint
                {
                    c.domains.insert(
                        antigem_providers::plan::destination(url)?
                            .host()
                            .ok_or(Error::Protocol)?
                            .into(),
                    );
                } else {
                    c.level = L::HostRequired
                }
                if server.endpoint.requires_secret() {
                    c.credentials.insert("MCP credential".into());
                }
                if kind == K::Tool
                    && (server.grants.tools.len() != 1
                        || !server.grants.prompts.is_empty()
                        || !server.grants.resources.is_empty())
                {
                    return Err(Error::InvalidMessage);
                }
                c.requested.extend(server.grants.tools.keys().cloned());
                server.connect = antigem_mcp::Connect::Disabled;
                json!(server)
            }
            K::Provider => {
                let mut p: Profile =
                    serde_json::from_value(payload.clone()).map_err(|_| Error::InvalidMessage)?;
                p.validate()?;
                if p.credential.is_some()
                    || !p.headers.is_empty()
                    || !p.route.headers.is_empty()
                    || !p.sources.is_empty()
                {
                    return Err(Error::Denied);
                }
                c.domains
                    .insert(p.validate()?.host().ok_or(Error::Protocol)?.into());
                p.route.preview_only = true;
                c.requested.push("profile template".into());
                json!(p)
            }
            K::Workflow => {
                let policy = antigem_flow::Policy {
                    mode: antigem_flow::Mode::Code,
                    ..Default::default()
                };
                let tools = policy
                    .tools
                    .iter()
                    .map(|name| (name.clone(), antigem_flow::Access::Read))
                    .collect();
                if payload["language"] == "structured" {
                    policy
                        .resolve(&Budget::process(), &tools)?
                        .prepare(payload, self.guard)?;
                } else {
                    c.level = L::HostRequired
                }
                c.requested.push("reviewed workflow template".into());
                payload.clone()
            }
            K::Role => {
                c.requested.push("model_route".into());
                c.level = L::HostRequired;
                payload.clone()
            }
            _ => return Err(Error::Unsupported),
        };
        if c.available() || kind == K::Role {
            c.definition = Some(validated)
        }
        self.report_item(c)
    }
    fn plugin_fields(&mut self, path: &str, format: F, meta: &Value) -> Result<()> {
        self.metadata(meta, format)?;
        if let Some(mcp) = meta.get("mcpServers") {
            if mcp.is_object() {
                self.servers(path, mcp, format, false)?
            } else {
                for p in names(mcp)? {
                    self.refer(&p, K::Mcp, format)?
                }
            }
        }
        if let Some(hooks) = meta.get("hooks") {
            if hooks.is_object() {
                self.external_hooks(path, format, hooks)?
            } else {
                for p in names(hooks)? {
                    self.refer(&p, K::Hook, format)?
                }
            }
        }
        for key in [
            "lspServers",
            "channels",
            "apps",
            "monitors",
            "sidecars",
            "scripts",
            "extensions",
        ] {
            if meta.get(key).is_some() {
                self.runtime(path, key, format)?;
            }
        }
        Ok(())
    }

    pub(super) fn discover(&mut self) -> Result<()> {
        let paths = self.stage.files.keys().cloned().collect::<BTreeSet<_>>();
        for path in &paths {
            self.guard.require_clean(path)?
        }
        for (path, fmt) in [
            (".claude-plugin/marketplace.json", F::ClaudeMarketplace),
            (".agents/plugins/marketplace.json", F::CodexMarketplace),
        ] {
            if paths.contains(path) {
                self.market(path, fmt)?
            }
        }
        if self.stage.source.marketplace && self.report.marketplaces.is_empty() {
            return Err(Error::Unavailable);
        }
        for location in ["LICENSE", "LICENSE.md", "LICENSE.txt", "COPYING"] {
            if paths.contains(location) {
                let file = &self.stage.files[location];
                self.report.header.license =
                    Some(format!("Declared in {location}, digest {}", file.digest));
                break;
            }
        }
        if !self.report.marketplaces.is_empty() {
            self.report.header.warnings.push(
                "Marketplace entries need individual inspection and separate activation.".into(),
            );
            return Ok(());
        }
        let mut portable_version = None;
        if paths.contains("plugin.json") {
            let data = self.json("plugin.json")?;
            match data["$schema"].as_str() {
                Some("https://antigravity.google/schemas/v1/plugin.json") => {
                    self.format = F::Antigravity
                }
                Some(v) if v.starts_with("https://agent-plugins.org/schemas/") => {
                    portable_version = Some(portable(&data)?.to_string());
                    self.format = F::Portable;
                }
                _ => {
                    self.report
                        .header
                        .warnings
                        .push("Ambiguous root manifest. No vendor runtime inferred.".into());
                    self.report.header.formats.insert(F::Unknown);
                }
            }
            if self.format != F::Unknown {
                self.plugin_fields("plugin.json", self.format, &data)?
            }
        }
        for (path, format) in [
            ("antigem-plugin.json", F::AntiGem),
            (".claude-plugin/plugin.json", F::Claude),
            (".antigravity-plugin/plugin.json", F::Antigravity),
            (".codex-plugin/plugin.json", F::Codex),
        ] {
            let overlay = self
                .overlay
                .as_ref()
                .filter(|m| {
                    matches!(
                        (m.format, format),
                        (F::ClaudeMarketplace, F::Claude) | (F::CodexMarketplace, F::Codex)
                    )
                })
                .cloned();
            if !paths.contains(path) && overlay.is_none() {
                continue;
            }
            let existing = if paths.contains(path) {
                Some(self.json(path)?)
            } else {
                None
            };
            let mut data = match overlay {
                Some(m) => m.merge(existing)?,
                None => existing.ok_or(Error::Unavailable)?,
            };
            if format == F::AntiGem {
                if data.get("grants").is_some() || data.get("auto_enable").is_some() {
                    return Err(Error::Denied);
                }
                if data["schema_version"] == 1 {
                    let mut entries = match data.get("components") {
                        None => vec![],
                        Some(v) => v.as_array().ok_or(Error::InvalidMessage)?.clone(),
                    };
                    for (key, kind) in [
                        ("skill_dirs", "skill"),
                        ("hook_files", "hook"),
                        ("agent_files", "role"),
                        ("provider_files", "provider"),
                        ("tool_mappings", "tool"),
                    ] {
                        if let Some(paths) = data
                            .as_object_mut()
                            .ok_or(Error::InvalidMessage)?
                            .remove(key)
                        {
                            for path in names(&paths)? {
                                entries.push(json!({"path":relative(&path)?,"kind":kind}))
                            }
                        }
                    }
                    if entries.len() > MAX_COMPONENTS {
                        return Err(Error::TooLarge);
                    }
                    data["components"] = Value::Array(entries);
                    data["schema_version"] = json!(2);
                    self.report.header.warnings.push("Normalized AntiGem manifest v1 to v2. Permissions require separate owner review.".into())
                }
            }
            let location = if paths.contains(path) {
                path
            } else {
                paths.first().ok_or(Error::Unavailable)?.as_str()
            };
            self.plugin_fields(location, format, &data)?;
            if self.format == F::Unknown {
                self.format = format
            }
        }
        if paths.contains("package.json") {
            let metadata = self.json("package.json")?;
            if let Some(pi) = metadata.get("pi") {
                self.report.header.formats.insert(F::Pi);
                if self.format == F::Unknown {
                    self.format = F::Pi
                }
                self.metadata(pi, F::Pi)?;
                if pi.get("extensions").is_some() {
                    self.runtime("package.json", "Pi extension", F::Pi)?
                }
                if let Some(name) = metadata["name"]
                    .as_str()
                    .and_then(|v| v.split('/').next_back())
                    .filter(|v| identifier(v))
                {
                    if self.report.header.name == "package" {
                        self.report.header.name = name.into()
                    }
                }
            }
            for key in ["scripts", "bin"] {
                if metadata.get(key).is_some() {
                    self.runtime("package.json", key, self.format)?
                }
            }
        }
        for path in [
            "opencode.json",
            ".opencode/opencode.json",
            "opencode.jsonc",
            ".opencode/opencode.jsonc",
        ] {
            if !paths.contains(path) {
                continue;
            }
            self.report.header.formats.insert(F::OpenCode);
            if self.format == F::Unknown {
                self.format = F::OpenCode
            }
            let v = if path.ends_with("jsonc") {
                jsonc(&self.stage.document(path, self.guard)?)?
            } else {
                self.json(path)?
            };
            if let Some(servers) = v.get("mcp") {
                self.servers(path, servers, F::OpenCode, false)?
            }
            if v.get("plugin").is_some() {
                self.runtime(path, "OpenCode plugin loader", F::OpenCode)?
            }
            for (key, kind) in [("agent", K::Role), ("command", K::Command)] {
                if let Some(map) = v[key].as_object() {
                    for (name, data) in map {
                        let mut c =
                            self.component(path, kind, name, L::HostRequired, F::OpenCode)?;
                        c.description = text(data, "description", 1024)?.unwrap_or_default();
                        if kind == K::Command
                            && data["template"]
                                .as_str()
                                .is_some_and(|v| !v.contains(['$', '\u{60}']) && !v.contains("! "))
                        {
                            c.level = L::Converted;
                            c.requested.push("instructions".into());
                        }
                        c.definition = Some(data.clone());
                        self.report_item(c)?;
                    }
                }
            }
        }
        if self.format == F::Unknown
            && paths.iter().any(|p| {
                p.starts_with("commands/") || p.starts_with("agents/") || p.starts_with("hooks/")
            })
        {
            self.format = F::Claude;
            self.report.header.formats.insert(F::Claude);
            self.report
                .header
                .warnings
                .push("Manifest-free layout. Only recognized data is eligible.".into())
        }
        for path in &paths {
            let file = &self.stage.files[path];
            let name = path.rsplit('/').next().unwrap_or(path);
            let (base, format) = if let Some(p) = path.strip_prefix("com.google.antigravity/") {
                if portable_version.is_none() {
                    self.runtime(path, "unbound vendor overlay", F::Antigravity)?;
                    continue;
                }
                (p, F::Antigravity)
            } else if let Some(p) = path.strip_prefix(".opencode/") {
                (p, F::OpenCode)
            } else if let Some(p) = path.strip_prefix(".pi/") {
                (p, F::Pi)
            } else {
                (path.as_str(), self.format)
            };
            let specified = self
                .referenced
                .iter()
                .filter(|(key, _)| path == *key || path.starts_with(&format!("{key}/")))
                .max_by_key(|(key, _)| key.len())
                .map(|(_, v)| *v);
            let executable = file.executable
                || path
                    .split('/')
                    .any(|s| matches!(s, "scripts" | "extensions" | "sidecars"))
                || matches!(
                    path.rsplit('.').next(),
                    Some(
                        "exe"
                            | "js"
                            | "cjs"
                            | "mjs"
                            | "ts"
                            | "so"
                            | "dll"
                            | "py"
                            | "sh"
                            | "wasm"
                            | "rhai"
                            | "bat"
                            | "ps1"
                            | "dylib"
                    )
                );
            if executable {
                self.runtime(path, "foreign executable or script", format)?
            }
            if name == "SKILL.md" {
                self.markdown(
                    path,
                    K::Skill,
                    if format == F::Unknown {
                        F::AgentSkills
                    } else {
                        format
                    },
                )?;
                self.report.header.formats.insert(F::AgentSkills);
                continue;
            }
            if let Some((kind, F::AntiGem)) = specified {
                if path.ends_with(".json")
                    && matches!(
                        kind,
                        K::Mcp | K::Tool | K::Hook | K::Workflow | K::Provider | K::Role
                    )
                {
                    self.native(path, kind)?;
                    continue;
                }
            }
            if base == "mcp.json"
                || base == ".mcp.json"
                || base == "mcp_config.json"
                || specified.is_some_and(|(k, _)| k == K::Mcp)
            {
                let data = self.json(path)?;
                let portable = base == "mcp.json" && format == F::Portable;
                if portable
                    && (data["$schema"]
                        != format!(
                            "https://agent-plugins.org/schemas/{}/mcp.schema.json",
                            portable_version.as_deref().ok_or(Error::Protocol)?
                        )
                        || data
                            .as_object()
                            .is_none_or(|v| v.keys().any(|k| k != "mcpServers" && k != "$schema")))
                {
                    self.report
                        .header
                        .warnings
                        .push("Mismatched portable MCP schema excluded".into());
                    continue;
                }
                let fmt = if base == "mcp_config.json" {
                    F::Antigravity
                } else {
                    format
                };
                self.servers(path, &data["mcpServers"], fmt, portable)?;
                continue;
            }
            if matches!(base, "hooks.json" | "hooks/hooks.json")
                || specified.is_some_and(|(k, _)| k == K::Hook)
            {
                let data = self.json(path)?;
                if format == F::Portable
                    && (portable_version.as_deref() != Some("1.1.0")
                        || data["$schema"]
                            != "https://agent-plugins.org/schemas/1.1.0/hooks.schema.json")
                {
                    self.report
                        .header
                        .warnings
                        .push("Mismatched portable hook schema excluded".into());
                }
                self.external_hooks(path, format, &data)?;
                continue;
            }
            if matches!(base, ".app.json" | "extension.json" | "sidecar.json")
                || specified.is_some_and(|(k, _)| k == K::Runtime)
            {
                self.runtime(path, "host integration", format)?;
                continue;
            }
            if path.contains("/references/")
                || base.starts_with("references/")
                || path.contains("/assets/")
                || base.starts_with("assets/")
            {
                if executable {
                    continue;
                }
                let (kind, capability) = if path.contains("references/") {
                    (K::Reference, "load reference")
                } else {
                    (K::Asset, "load asset")
                };
                let mut c = self.component(
                    path,
                    kind,
                    &format!("file-{}", &hash(path)[..16]),
                    L::Native,
                    format,
                )?;
                c.description = path.clone();
                c.requested.push(capability.into());
                self.report_item(c)?;
                continue;
            }
            if !name.ends_with(".md") {
                continue;
            }
            let selected = match base.split('/').next() {
                Some("agents" | "agent") => Some((K::Role, format)),
                Some("commands" | "command") => Some((K::Command, format)),
                Some("rules") => Some((K::Rule, format)),
                Some("prompts") => Some((K::Prompt, format)),
                Some("skills") if base.matches('/').count() == 1 => {
                    Some((K::Prompt, F::AppExtension))
                }
                _ => specified.filter(|(k, _)| k.text() && *k != K::Skill || *k == K::Role),
            };
            if let Some((kind, format)) = selected {
                self.markdown(path, kind, format)?
            }
        }
        if let Some(license) = self.report.header.license.as_ref() {
            self.guard.require_clean(license)?;
        }
        Ok(())
    }
}

/// Convert data-only JSONC with comments and trailing commas to strict JSON.
/// Quoted strings are left intact. Never evaluate keys, expressions or imports.
fn jsonc(input: &str) -> Result<Value> {
    let mut bytes = input.as_bytes().to_vec();
    let mut i = 0;
    let mut pending_comma = None;
    while i < bytes.len() {
        match bytes[i] {
            b'"' => {
                pending_comma = None;
                i += 1;
                while i < bytes.len() {
                    if bytes[i] == b'"' {
                        i += 1;
                        break;
                    }
                    i += if bytes[i] == b'\\' { 2 } else { 1 };
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                while i < bytes.len() && bytes[i] != b'\n' {
                    bytes[i] = b' ';
                    i += 1
                }
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                let n = bytes[i + 2..]
                    .windows(2)
                    .position(|w| w == b"*/")
                    .ok_or(Error::InvalidMessage)?;
                bytes[i..i + 4 + n].fill(b' ');
                i += 4 + n;
            }
            b',' => {
                pending_comma = Some(i);
                i += 1;
            }
            b'}' | b']' => {
                if let Some(comma) = pending_comma.take() {
                    bytes[comma] = b' '
                }
                i += 1
            }
            b if b.is_ascii_whitespace() => i += 1,
            _ => {
                pending_comma = None;
                i += 1
            }
        }
    }
    antigem_providers::json::parse(&bytes)
}
