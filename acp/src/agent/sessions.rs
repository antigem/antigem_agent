use super::*;

#[derive(Clone, Serialize, Deserialize)]
pub(super) struct Options {
    pub signature: String,
    pub model: RequestId,
    pub mode: String,
    pub thought: String,
    pub title: Option<String>,
    pub system: Option<(bool, String)>,
}
pub(super) struct Open {
    pub side: RefCell<Option<extensions::Ticket>>,
    #[cfg(feature = "delegation")]
    pub children: RefCell<Option<children::Bridge>>,
    pub editor: Editor,
    pub options: RefCell<Options>,
    revision: Cell<u64>,
    pub uses: antigem_native::policy::Uses,
    #[cfg(feature = "mcp")]
    pub servers: BTreeSet<RequestId>,
    _lease: Lease,
    _slot: tokio::sync::OwnedSemaphorePermit,
}
impl Open {
    pub fn store(&self) -> &SqlStore {
        self.editor.store()
    }
    pub fn id(&self) -> &SessionId {
        &self.store().binding().session_id
    }
    pub fn save(&self, value: Options) -> Result<()> {
        self.revision
            .set(self.editor.update(self.revision.get(), &value)?);
        self.side.borrow_mut().take();
        self.options.replace(value);
        Ok(())
    }
}
impl Options {
    fn modes(cfg: &Config) -> Vec<&'static str> {
        let mut modes = vec!["chat"];
        if cfg
            .models
            .values()
            .all(|m| m.profile.route.dialect.caps().tools)
            && cfg.default_profile().preset != Preset::Blank
        {
            modes.push("review");
            if cfg.default_profile().preset == Preset::Coding
                && cfg.policy.mode != antigem_native::policy::Mode::ReadOnly
            {
                modes.push("coding")
            }
        }
        modes
    }
    fn defaults(a: &Agent) -> Self {
        let modes = Self::modes(&a.config);
        Self {
            signature: a.signature.clone(),
            model: a.config.default_model.clone(),
            mode: modes.last().unwrap().to_string(),
            thought: "default".into(),
            title: None,
            system: None,
        }
    }
    pub fn profile(&self, cfg: &Config) -> Result<Profile> {
        let m = cfg.models.get(&self.model).ok_or(Error::RevisionConflict)?;
        let mut p = m.profile.clone();
        if self.thought != "default" {
            let key = RequestId::new(&self.thought)?;
            let changes = m.reasoning.get(&key).ok_or(Error::RevisionConflict)?;
            p.route.overlays.extend(changes.clone());
        }
        if let Some((replace, text)) = &self.system {
            if *replace {
                p.base = Some(text.clone())
            } else {
                p.sources.push(Source {
                    id: "editor-system".into(),
                    revision: 1,
                    kind: SourceKind::Guidance,
                    enabled: true,
                    required: true,
                    text: Some(text.clone()),
                })
            }
        }
        p.validate()?;
        Ok(p)
    }
    fn select(&mut self, cfg: &Config, key: &str, value: &str) -> Answer<()> {
        match key {
            "model" => {
                let id = RequestId::new(value)?;
                if !cfg.models.contains_key(&id) {
                    return Err(Fault::PARAMS);
                }
                if self.model != id {
                    self.model = id;
                    self.thought = "default".into()
                }
            }
            "mode" if Self::modes(cfg).contains(&value) => self.mode = value.into(),
            "reasoning" if !cfg.models[&self.model].reasoning.is_empty() => {
                if value != "default"
                    && !cfg.models[&self.model]
                        .reasoning
                        .contains_key(&RequestId::new(value)?)
                {
                    return Err(Fault::PARAMS);
                }
                self.thought = value.into();
            }
            _ => return Err(Fault::PARAMS),
        }
        Ok(())
    }
    fn initial(&mut self, p: &Value, cfg: &Config, guard: &Privacy) -> Answer<()> {
        if let Some(entries) = p.get("configOptions") {
            let entries = entries.as_array().ok_or(Fault::PARAMS)?;
            if entries.len() > 64 {
                return Err(Fault::LIMIT);
            }
            let mut seen = BTreeSet::new();
            for item in entries {
                let key = field(item, "configId")?;
                if !seen.insert(key) {
                    return Err(Fault::PARAMS);
                }
                if item["type"] == "boolean" {
                    if !item["value"].is_boolean() {
                        return Err(Fault::PARAMS);
                    }
                    continue;
                }
                let v = item["value"].as_str().ok_or(Fault::PARAMS)?;
                if !item["type"].is_null() && item["type"] != "select" {
                    continue;
                }
                // V1 ignores well-formed but unavailable initial selections.
                let _ = self.select(cfg, key, v);
            }
        }
        if let Some(prompt) = p.get("systemPrompt").filter(|v| !v.is_null()) {
            if !cfg.services.system_prompt || cfg.default_profile().preset == Preset::Blank {
                return Err(Fault::PARAMS);
            }
            let replace = match prompt.get("mode").map(Value::as_str) {
                Some(Some("append")) => false,
                Some(Some("override")) if cfg.services.override_prompt => true,
                _ => return Err(Fault::PARAMS),
            };
            let items = prompt["content"]
                .as_array()
                .filter(|v| !v.is_empty() && v.len() <= 32)
                .ok_or(Fault::PARAMS)?;
            let mut parts = vec![];
            for item in items {
                if item["type"] != "text" {
                    return Err(Fault::PARAMS);
                }
                parts.push(field(item, "text")?);
            }
            let text = parts.join("\n");
            if text.len() > 16384 {
                return Err(Fault::PARAMS);
            }
            guard.require_clean(&text)?;
            self.system = Some((replace, text));
        }
        self.profile(cfg)?;
        Ok(())
    }
    pub fn options(&self, cfg: &Config) -> Value {
        let modes = Self::modes(cfg);
        let mut options = vec![
            json!({"id":"mode","name":"Mode","type":"select","category":"mode","currentValue":self.mode,
                "options":modes.iter().map(|v|json!({"value":v,"name":v})).collect::<Vec<_>>()}),
            json!({"id":"model","name":"Model","type":"select","category":"model","currentValue":self.model,
                "options":cfg.models.iter().map(|(id,m)|json!({"value":id,"name":m.name})).collect::<Vec<_>>()}),
        ];
        let levels = &cfg.models[&self.model].reasoning;
        if !levels.is_empty() {
            let mut values = vec![json!({"value":"default","name":"Profile default"})];
            values.extend(levels.keys().map(|v| json!({"value":v,"name":v})));
            options.push(json!({"id":"reasoning","type":"select","name":"Reasoning","category":"thought_level","currentValue":self.thought,"options":values}));
        }
        json!({"modes":{"currentModeId":self.mode,"availableModes":modes.iter().map(|v|json!({"id":v,"name":v})).collect::<Vec<_>>()},
            "configOptions":options})
    }
}

impl Agent {
    pub(super) fn opened(&self, id: &SessionId) -> Answer<Rc<Open>> {
        self.opened.borrow().get(id).cloned().ok_or(Fault::MISSING)
    }
    fn directory(&self, p: &Value) -> Answer<()> {
        let path = PathBuf::from(field(p, "cwd")?);
        if !path.is_absolute() || path != self.root || Workspace::identity(&path)? != self.workspace
        {
            return Err(Fault::DENIED);
        }
        if p.get("additionalDirectories")
            .is_some_and(|v| v.as_array().is_none_or(|items| !items.is_empty()))
        {
            return Err(Fault::PARAMS);
        }
        Ok(())
    }
    fn stored(&self, id: &SessionId) -> Answer<(u64, Options)> {
        let (revision, settings) = self.scope.metadata::<Options>(id)?;
        if settings.signature != self.signature {
            return Err(Fault::CONFLICT);
        }
        Ok((revision, settings))
    }
    /// Exclusive local operator recovery. Never exposed to an RPC client.
    pub fn recover(&self, id: &SessionId) -> Result<Editor> {
        if self.connected.get() || Workspace::identity(&self.root)? != self.workspace {
            return Err(Error::Denied);
        }
        let (revision, _) = self.stored(id).map_err(Fault::engine)?;
        self.scope.open(
            id,
            revision,
            Clock {
                unix_ms: wall(),
                monotonic_ms: 0,
            },
        )
    }
    fn list(&self, p: &Value) -> Answer {
        if let Some(path) = p.get("cwd").filter(|v| !v.is_null()) {
            let query = PathBuf::from(path.as_str().ok_or(Fault::PARAMS)?);
            if !query.is_absolute() {
                return Err(Fault::PARAMS);
            }
            if query != self.root {
                return Ok(json!({"sessions":[]}));
            }
        }
        let cursor = p
            .get("cursor")
            .filter(|v| !v.is_null())
            .map(|v| {
                let token = v.as_str().ok_or(Fault::PARAMS)?;
                let (id, tag) = token.split_once('.').ok_or(Fault::PARAMS)?;
                let id = SessionId::new(id)?;
                if stamp(&(&self.signature, &id))? != tag {
                    return Err(Fault::PARAMS);
                }
                Ok::<_, Fault>(id)
            })
            .transpose()?;
        let ids = self.scope.list(cursor.as_ref(), 21)?;
        let mut sessions = vec![];
        for id in ids.iter().take(20) {
            let (_, settings) = self.scope.metadata::<Options>(id)?;
            let mut item = json!({"sessionId":id,"cwd":self.root});
            if let Some(title) = settings.title {
                item["title"] = title.into()
            }
            sessions.push(item);
        }
        let mut result = json!({"sessions":sessions});
        if ids.len() > 20 {
            let id = &ids[19];
            result["nextCursor"] =
                format!("{}.{}", id.as_str(), stamp(&(&self.signature, id))?).into();
        }
        Ok(result)
    }
    fn selected_servers(&self, p: &Value) -> Answer<BTreeSet<RequestId>> {
        let servers = p
            .get("mcpServers")
            .map(|v| v.as_array().map(Vec::as_slice).ok_or(Fault::PARAMS))
            .transpose()?
            .unwrap_or_default();
        if servers.is_empty() {
            return Ok(BTreeSet::new());
        }
        #[cfg(feature = "mcp")]
        {
            self.match_servers(servers)
        }
        #[cfg(not(feature = "mcp"))]
        {
            Err(Fault::DENIED)
        }
    }
    async fn close(&self, key: &Id, id: &SessionId, delete: bool, stop: &Stop) -> Answer {
        if delete && !self.config.services.delete {
            return Err(Fault::METHOD);
        }
        let mut changed = self.changed.subscribe();
        self.cancel(Some(id), Some(key));
        loop {
            changed.borrow_and_update();
            if !self
                .active
                .borrow()
                .iter()
                .any(|(k, a)| k != key && a.session.as_ref() == Some(id))
            {
                break;
            }
            tokio::select! {
                _=changed.changed()=>{},
                _=stop.stopped()=>return Err(Fault::CANCELLED)
            }
        }
        let opened = self.opened.borrow_mut().remove(id);
        if delete {
            if let Some(active) = opened {
                active.editor.delete()?
            } else {
                let (version, _) = self.stored(id)?;
                self.scope
                    .open(
                        id,
                        version,
                        Clock {
                            unix_ms: wall(),
                            monotonic_ms: 0,
                        },
                    )?
                    .delete()?;
            }
        }
        Ok(json!({}))
    }
    async fn setup(
        &self,
        peer: &Peer,
        key: &Id,
        method: &str,
        p: &Value,
        auth: &Authenticated,
        stop: &Stop,
    ) -> Answer {
        self.directory(p)?;
        let id = p
            .get("sessionId")
            .map(|v| SessionId::new(v.as_str().ok_or(Error::InvalidId)?))
            .transpose()?;
        if method == "session/new" && id.is_some() {
            return Err(Fault::PARAMS);
        }
        if !matches!(method, "session/new" | "session/options") && id.is_none() {
            return Err(Fault::PARAMS);
        }
        let (mut revision, mut options) = match &id {
            Some(id) => self.stored(id)?,
            None => (1, Options::defaults(self)),
        };
        if method == "session/options" {
            return Ok(options.options(&self.config));
        }
        if method == "session/fork" && !self.config.services.fork {
            return Err(Fault::METHOD);
        }
        // A slow load already owns a session before its replay completes.
        let slot = self
            .slots
            .clone()
            .try_acquire_owned()
            .map_err(|_| Fault::BUSY)?;
        if p.get("cursorId").is_some() {
            return Err(Fault::PARAMS);
        }
        let lease = self.db.budget().reserve(Kind::Inactive, None, 65536)?;
        options.initial(p, &self.config, &auth.privacy)?;
        let _servers = self.selected_servers(p)?;
        let opened = if let Some(id) = &id {
            self.opened.borrow().get(id).cloned()
        } else {
            None
        };
        let time = Clock {
            unix_ms: wall(),
            monotonic_ms: 0,
        };
        let mut response = options.options(&self.config);
        let editor = match method {
            "session/new" => {
                let profile = self.config.default_profile();
                let binding = Binding {
                    thread_id: ThreadId::new(random_id("thread")?)?,
                    session_id: SessionId::new(random_id("editor")?)?,
                    host: HostId::new("desktop")?,
                    workspace: self.workspace.clone(),
                    provider: profile.provider.clone(),
                    account: profile.account.clone(),
                    profile: profile.id.clone(),
                    owner_generation: 1,
                };
                let editor = self.scope.create(binding, &options)?;
                response["sessionId"] = json!(editor.store().id());
                editor
            }
            "session/fork" => {
                let id = id.as_ref().ok_or(Fault::PARAMS)?;
                let source;
                let old = match &opened {
                    Some(s) => &s.editor,
                    None => {
                        source = self.scope.open(id, revision, time)?;
                        &source
                    }
                };
                options.title = None;
                let copy = old.fork(
                    SessionId::new(random_id("editor")?)?,
                    ThreadId::new(random_id("thread")?)?,
                    &options,
                )?;
                revision = 1;
                response["sessionId"] = json!(copy.store().id());
                copy
            }
            "session/load" | "session/resume" => {
                if opened.is_some() {
                    return Err(Fault::BUSY);
                }
                let ed = self
                    .scope
                    .open(id.as_ref().ok_or(Fault::PARAMS)?, revision, time)?;
                revision = ed.update(revision, &options)?;
                ed
            }
            _ => return Err(Fault::METHOD),
        };
        let active = Rc::new(Open {
            side: Default::default(),
            #[cfg(feature = "delegation")]
            children: Default::default(),
            editor,
            options: RefCell::new(options),
            revision: Cell::new(revision),
            uses: self.uses.clone(),
            #[cfg(feature = "mcp")]
            servers: _servers,
            _lease: lease,
            _slot: slot,
        });
        if method == "session/load" {
            let last = active.store().summary()?.cursor;
            updates::publish(peer, &active, 0, last, true, stop, &auth.privacy).await?;
        }
        stop.check()?;
        self.check(auth)?;
        let sid = active.id().clone();
        self.opened.borrow_mut().insert(sid.clone(), active);
        self.after
            .borrow_mut()
            .insert(key.clone(), (peer.clone(), sid));
        Ok(response)
    }
    pub(super) async fn session(
        &self,
        peer: &Peer,
        key: &Id,
        method: &str,
        p: &Value,
        auth: &Authenticated,
        stop: &Stop,
    ) -> Answer {
        match method {
            "session/list" => return self.list(p),
            "session/options" | "session/load" | "session/resume" | "session/new"
            | "session/fork" => return self.setup(peer, key, method, p, auth, stop).await,
            _ => {}
        }
        let id = session_id(p)?;
        if matches!(method, "session/close" | "session/delete") {
            return self.close(key, &id, method == "session/delete", stop).await;
        }
        if method == "session/set_title" {
            let title = field(p, "title")?.trim();
            if title.is_empty() || title.len() > 256 || title.chars().any(char::is_control) {
                return Err(Fault::PARAMS);
            }
            auth.privacy.require_clean(title)?;
            let (revision, mut options) = self.stored(&id)?;
            options.title = Some(title.to_owned());
            if let Ok(active) = self.opened(&id) {
                active.save(options)?;
                updates::emit(
                    peer,
                    &id,
                    json!({"sessionUpdate":"session_info_update","title":title}),
                )
                .await?;
            } else {
                let editor = self.scope.open(
                    &id,
                    revision,
                    Clock {
                        unix_ms: wall(),
                        monotonic_ms: 0,
                    },
                )?;
                editor.update(revision, &options)?;
            }
            return Ok(json!({"title":title}));
        }
        let session = self.opened(&id)?;
        let mut next = session.options.borrow().clone();
        let old = next.mode.clone();
        if method == "session/set_mode" {
            next.select(&self.config, "mode", field(p, "modeId")?)?
        } else {
            if !p["type"].is_null() && p["type"] != "select" {
                return Err(Fault::PARAMS);
            }
            next.select(&self.config, field(p, "configId")?, field(p, "value")?)?
        }
        let options = next.options(&self.config)["configOptions"].take();
        let mode = next.mode.clone();
        session.save(next)?;
        if mode != old {
            updates::emit(
                peer,
                &id,
                json!({"sessionUpdate":"current_mode_update","currentModeId":mode}),
            )
            .await?
        }
        if method == "session/set_mode" {
            updates::emit(
                peer,
                &id,
                json!({"sessionUpdate":"config_option_update","configOptions":options}),
            )
            .await?;
            Ok(json!({}))
        } else {
            Ok(json!({"configOptions":options}))
        }
    }
}
