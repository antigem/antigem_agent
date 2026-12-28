use super::*;
use agents::{Findings, Invocation, State, Trigger};
const HELP: &str = "Enter @role or @role/target followed by the task. Inspect assignments before /agent-start DIGEST. /agents lists roles. /agent-status, /agent-spend, /agent-result CHILD, /agent-cancel CHILD and /agent-pending work during another request. Answer with /agent-approve CHILD DECISION or /agent-deny CHILD DECISION.";
fn child(s: &str) -> Result<SessionId> {
    SessionId::new(s)
}
fn nonce() -> Result<Id> {
    Id::new(random_id("operator")?)
}
fn amount(s: &str) -> Result<Option<Charge>> {
    match s {
        "none" => Ok(None),
        "unknown" => Ok(Some(Charge::Unknown(None))),
        _ => Ok(Some(Charge::Reported(
            s.parse().map_err(|_| Error::InvalidMessage)?,
        ))),
    }
}
impl Panel {
    pub(super) fn start(c: Coordinator, local: Rc<dyn agents::Executor>) -> Result<Self> {
        let operator = c.operator()?;
        let roles = c
            .config()
            .roles
            .iter()
            .filter_map(|(id, r)| {
                (r.enabled() && r.invocation != Invocation::Manual).then_some(id.clone())
            })
            .collect();
        let model = c.client(ActorId::new("main-model")?, roles, u64::MAX, true)?;
        let core = c.clone();
        let mut rx = c.wakeups();
        let driver = spawn_local(async move {
            loop {
                rx.borrow_and_update();
                if let Err(e) = core.drain(local.clone(), now()).await {
                    eprintln!("Child scheduler stopped {e}");
                    break;
                }
                if rx.changed().await.is_err() {
                    break;
                }
            }
        });
        let mut rx = c.wakeups();
        let admin = operator.clone();
        let core = c.clone();
        let mut cursor = *rx.borrow();
        let monitor = spawn_local(async move {
            let mut shown = BTreeSet::new();
            loop {
                rx.borrow_and_update();
                let Ok(page) = admin.events(cursor, 50, now()) else {
                    break;
                };
                for (_, e) in page.events {
                    if e.state.terminal() {
                        match admin.status(&e.child, now()) {
                            Ok(status) => eprintln!("[Child status] {}", serde_json::json!(status)),
                            Err(reason) => eprintln!("Status unavailable {reason}"),
                        }
                    }
                }
                cursor = page.cursor;
                let pending = core.pending();
                shown.retain(|id| pending.iter().any(|a| &a.id == id));
                for p in pending {
                    if shown.insert(p.id.clone()) {
                        eprintln!("[Child approval] {}", serde_json::json!(p));
                    }
                }
                if !page.more && rx.changed().await.is_err() {
                    break;
                }
            }
        });
        eprintln!("Agent tree {}", c.owner().root.as_str());
        eprintln!("{HELP}");
        Ok(Self {
            orphaned: c.reservations()?.into_keys().collect(),
            c,
            operator,
            model,
            pending: None,
            driver,
            monitor,
        })
    }
    fn preview(&mut self, a: Assignment, intent: Intent) -> Result<()> {
        self.pending = None;
        let p = self.c.preview(&self.operator, a, intent, now())?;
        print_json(&p)?;
        if p.resolution.selected.is_some() {
            if !p.resolution.confirmation {
                let receipt = self.c.admit(&self.operator, &p, None, now())?;
                return print_json(&receipt);
            }
            eprintln!(
                "Use /agent-start {} to delegate this exact assignment.",
                p.approval
            )
        } else {
            eprintln!(
                "No automatic selection. Choose an eligible /agent-target ID or explicitly /agent-override ID for a locked route."
            )
        }
        self.pending = Some(p);
        Ok(())
    }
    pub fn control(&mut self, value: &str) -> Result<bool> {
        let value = value.trim();
        let mut pieces = value.split_whitespace();
        let key = pieces.next().unwrap_or("");
        let rest = value[key.len()..].trim();
        let fields = pieces.collect::<Vec<_>>();
        if value.starts_with('@') {
            let (a, c) = Choice::mention(value, nonce()?)?;
            self.preview(a, Intent::Owner(c))?;
            return Ok(true);
        }
        if key != "/agents" && !key.starts_with("/agent-") {
            return Ok(false);
        }
        match (key, fields.as_slice()) {
            ("/agents", []) => print_json(&self.operator.list(now())?)?,
            ("/agents", [role]) => print_json(&self.operator.describe(&Id::new(*role)?, now())?)?,
            ("/agent-help", []) => eprintln!("{HELP}"),
            ("/agent-plan", _) => {
                self.preview(decode(rest.as_bytes())?, Intent::Owner(Choice::default()))?
            }
            ("/agent-rule", _) => {
                #[derive(Deserialize)]
                #[serde(deny_unknown_fields)]
                struct Rule {
                    trigger: Trigger,
                    task: Assignment,
                }
                let rule: Rule = decode(rest.as_bytes())?;
                self.preview(rule.task, Intent::Automatic(rule.trigger))?
            }
            ("/agent-target" | "/agent-override", [id]) => {
                let a = self.pending.as_ref().ok_or(Error::StaleReply)?.task.clone();
                self.preview(
                    a,
                    Intent::Owner(Choice {
                        target: Some(Id::new(*id)?),
                        override_pin: key == "/agent-override",
                    }),
                )?
            }
            ("/agent-start", [stamp]) => {
                if self.driver.is_finished() {
                    return Err(Error::Unavailable);
                }
                let p = self.pending.as_ref().ok_or(Error::StaleReply)?;
                let r = self.c.admit(&self.operator, p, Some(stamp), now())?;
                self.pending = None;
                print_json(&r)?
            }
            ("/agent-spend", []) => print_json(
                &serde_json::json!({"totals":self.c.totals()?,"other_reservations":self.c.reservations()?}),
            )?,
            ("/agent-status", []) => print_json(&self.c.statuses()?)?,
            ("/agent-status", [id]) => print_json(&self.operator.status(&child(id)?, now())?)?,
            ("/agent-events", [after]) => print_json(&self.operator.events(
                after.parse().map_err(|_| Error::InvalidMessage)?,
                50,
                now(),
            )?)?,
            ("/agent-result", [id]) => print_json(&self.operator.result(&child(id)?, now())?)?,
            ("/agent-send", [id, _, ..]) => print_json(&self.operator.send(
                &child(id)?,
                &nonce()?,
                rest[id.len()..].trim(),
                now(),
            )?)?,
            ("/agent-cancel", [id]) => {
                print_json(&self.operator.cancel(&child(id)?, &nonce()?, now())?)?
            }
            ("/agent-choose", [id, decision, target]) => self.c.choose(
                self.operator.actor(),
                &DecisionId::new(*decision)?,
                &child(id)?,
                Id::new(*target)?,
                now(),
            )?,
            ("/agent-pending", []) => print_json(&self.c.pending())?,
            ("/agent-approve" | "/agent-deny", [id, decision]) => {
                self.c.decide(
                    self.operator.actor(),
                    &DecisionId::new(*decision)?,
                    &child(id)?,
                    key == "/agent-approve",
                    now(),
                )?;
                eprintln!("Child decision recorded")
            }
            ("/agent-spawning", ["off" | "on"]) => self.c.set_spawning(rest == "on")?,
            ("/agent-automatic", ["block" | "unblock"]) => {
                self.c.block_automatic(rest == "block")?
            }
            ("/agent-resume", [id, generation, "confirm"]) => self.c.resume(
                self.operator.actor(),
                &child(id)?,
                generation.parse().map_err(|_| Error::InvalidMessage)?,
                now(),
            )?,
            ("/agent-resolve", [id, charge, "confirm"]) => self.c.reconcile(
                self.operator.actor(),
                &child(id)?,
                amount(charge)?,
                Findings {
                    summary: "Owner reconciled the operation. No request was repeated.".into(),
                    ..Default::default()
                },
                now(),
            )?,
            ("/agent-close-reservation", [id, cost, "confirm"]) => {
                let key = Id::new(*id)?;
                if !self.orphaned.contains(&key) {
                    return Err(Error::Denied);
                }
                self.c.settle(&key, amount(cost)?, 0, 0)?;
                self.orphaned.remove(&key);
            }
            _ => return Err(Error::InvalidMessage),
        }
        Ok(true)
    }
    pub fn expose(&self, map: &mut agents::local::Schemas) -> Result<()> {
        if !self.model.list(now())?.is_empty() {
            for (key, schema) in tools::schemas() {
                if map.insert(key, schema).is_some() {
                    return Err(Error::RequestConflict);
                }
            }
        }
        Ok(())
    }
    fn cancel(&self) -> Result<()> {
        self.c.set_spawning(false)?;
        for d in self.c.statuses()? {
            if !d.state.terminal() && d.state != State::Cancelling {
                self.operator.cancel(&d.receipt.child, &nonce()?, now())?;
            }
        }
        Ok(())
    }
    pub async fn console(
        &mut self,
        rx: &mut mpsc::Receiver<String>,
        always: bool,
        stop: bool,
    ) -> Result<()> {
        let mut events = self.c.wakeups();
        let mut stopping = stop;
        if stop {
            self.cancel()?
        }
        loop {
            events.borrow_and_update();
            if self.driver.is_finished() {
                return Err(Error::Interrupted);
            }
            if (stopping || !always) && self.c.outstanding()? == 0 {
                break;
            }
            tokio::select! {
                v=rx.recv(),if !stopping=>{
                    match v.as_deref(){
                        None|Some("stop"|"exit")=>{self.cancel()?;stopping=true;}
                        Some(line)=>match self.control(line){
                            Ok(true)=>{},
                            Ok(false)=>eprintln!("{HELP}"),
                            Err(e)=>eprintln!("Child control {e}")
                        }
                    }
                }
                _=events.changed()=>{},
                _=tokio::time::sleep(Duration::from_secs(5)),if stopping=>return Err(Error::Interrupted),
            }
        }
        print_json(&self.c.totals()?)
    }
}
