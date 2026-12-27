use super::*;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Pointer {
    Folder { path: String },
    External { source: Source },
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Entry {
    pub name: String,
    pub format: Format,
    pub source: Pointer,
    pub strict: bool,
    pub version: Option<String>,
    pub overlay: Value,
}
fn pointer(v: &Value) -> Result<Pointer> {
    let folder = |path: &str| -> Result<Pointer> {
        if !path.starts_with("./") {
            return Err(Error::Denied);
        }
        Ok(Pointer::Folder {
            path: relative(path)?,
        })
    };
    if let Some(raw) = v.as_str() {
        if raw.starts_with("./") {
            return folder(raw);
        }
        if let Some(entry) = raw.strip_prefix("marketplace:") {
            return Ok(Pointer::External {
                source: Source::parse(&format!("/plugin install {entry}"), Target::Agent)?,
            });
        }
        let source = Source::parse(raw, Target::Agent)?;
        if !matches!(source.origin, Origin::GitHub { .. }) {
            return Err(Error::Denied);
        }
        return Ok(Pointer::External { source });
    }
    let item = |k: &str| v[k].as_str().ok_or(Error::InvalidMessage);
    match v["source"].as_str() {
        Some("local") => folder(item("path")?),
        Some("github" | "git-subdir" | "url") => {
            let slug = v["repo"]
                .as_str()
                .or_else(|| v["url"].as_str())
                .ok_or(Error::InvalidMessage)?;
            let mut source = Source::parse(slug, Target::Agent)?;
            let Origin::GitHub {
                reference,
                subpath,
                tree_hint,
                ..
            } = &mut source.origin
            else {
                return Err(Error::Denied);
            };
            if let Some(sha) = v.get("sha") {
                let sha = sha
                    .as_str()
                    .filter(|s| crate::source::immutable(s))
                    .ok_or(Error::Denied)?;
                *reference = sha.to_owned();
                *tree_hint = false;
            } else if let Some(r) = v.get("ref") {
                *reference = r.as_str().ok_or(Error::InvalidMessage)?.to_string()
            }
            if let Some(folder) = v.get("path") {
                *subpath = relative(folder.as_str().ok_or(Error::InvalidMessage)?)?
            }
            source.validate()?;
            Ok(Pointer::External { source })
        }
        _ => Err(Error::Unsupported),
    }
}
impl Inspector<'_> {
    pub(super) fn market(&mut self, path: &str, format: Format) -> Result<()> {
        let data = self.json(path)?;
        self.report.header.formats.insert(format);
        let name = data["name"].as_str().unwrap_or("marketplace");
        if !identifier(name) {
            return Err(Error::InvalidId);
        }
        self.report.header.name = name.into();
        let plugins = data["plugins"]
            .as_array()
            .filter(|a| !a.is_empty() && a.len() <= MAX_COMPONENTS)
            .ok_or(Error::InvalidMessage)?;
        for plugin in plugins {
            let name = plugin["name"]
                .as_str()
                .filter(|s| identifier(s))
                .ok_or(Error::InvalidMessage)?;
            let source = pointer(&plugin["source"])?;
            if let Pointer::Folder { path } = &source {
                if !self
                    .stage
                    .files
                    .keys()
                    .any(|k| k.starts_with(&format!("{path}/")))
                {
                    return Err(Error::Unavailable);
                }
            }
            let strict = plugin
                .get("strict")
                .map(|v| v.as_bool().ok_or(Error::InvalidMessage))
                .transpose()?
                .unwrap_or(true);
            let mut overlay = plugin.clone();
            overlay
                .as_object_mut()
                .ok_or(Error::InvalidMessage)?
                .retain(|k, _| {
                    matches!(
                        k.as_str(),
                        "name"
                            | "version"
                            | "description"
                            | "author"
                            | "license"
                            | "commands"
                            | "agents"
                            | "skills"
                            | "hooks"
                            | "mcpServers"
                            | "outputStyles"
                            | "themes"
                            | "dependencies"
                    )
                });
            let entry = Entry {
                name: name.into(),
                format,
                source,
                strict,
                version: plugin["version"].as_str().map(str::to_owned),
                overlay,
            };
            self.charge(&entry)?;
            if self
                .report
                .marketplaces
                .insert(name.to_string(), entry)
                .is_some()
            {
                return Err(Error::RequestConflict);
            }
        }
        Ok(())
    }
}
impl Entry {
    pub fn merge(&self, mut manifest: Option<Value>) -> Result<Value> {
        let Some(mut base) = manifest.take() else {
            return Ok(self.overlay.clone());
        };
        if base["name"] != self.name {
            return Err(Error::RequestConflict);
        }
        if self.format == Format::CodexMarketplace {
            return Ok(base);
        }
        for k in [
            "commands",
            "agents",
            "skills",
            "hooks",
            "outputStyles",
            "themes",
            "mcpServers",
        ] {
            let Some(extra) = self.overlay.get(k) else {
                continue;
            };
            if !self.strict {
                return Err(Error::RequestConflict);
            }
            if let Some(prior) = base.get(k) {
                if prior.is_object() && extra.is_object() {
                    let mut merged = prior.as_object().unwrap().clone();
                    for (key, v) in extra.as_object().unwrap() {
                        if k != "hooks" && merged.contains_key(key) {
                            return Err(Error::RequestConflict);
                        }
                        merged.insert(key.clone(), v.clone());
                    }
                    base[k] = Value::Object(merged)
                } else if matches!(
                    k,
                    "commands" | "agents" | "skills" | "outputStyles" | "themes"
                ) {
                    let flatten =
                        |v: &Value| v.as_array().cloned().unwrap_or_else(|| vec![v.clone()]);
                    let mut combined = flatten(prior);
                    combined.extend(flatten(extra));
                    base[k] = Value::Array(combined);
                } else {
                    return Err(Error::RequestConflict);
                }
            } else {
                base[k] = extra.clone()
            }
        }
        for field in [
            "version",
            "license",
            "description",
            "author",
            "dependencies",
        ] {
            if base.get(field).is_none() && self.overlay.get(field).is_some() {
                base[field] = self.overlay[field].clone()
            }
        }
        Ok(base)
    }
}
