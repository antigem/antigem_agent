//! Append-only workflow admission and per-step intent. A repeated key is a
//! lookup or a conflict, never a new execution. Bodies and scripts stay out
//! of this ledger. The ordinary session retention policy still applies.
use super::*;
use antigem_engine::Permit;
pub(crate) const MIGRATE: &str = "
CREATE TABLE flow_runs(
 session TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,id TEXT NOT NULL,
 digest TEXT NOT NULL,run TEXT NOT NULL,effect TEXT NOT NULL,language TEXT NOT NULL,
 created INTEGER NOT NULL,ended INTEGER,state TEXT NOT NULL,summary BLOB,
 PRIMARY KEY(session,id),UNIQUE(session,effect)
) WITHOUT ROWID;
CREATE INDEX flow_open ON flow_runs(session,state);
CREATE TABLE flow_steps(
 session TEXT NOT NULL,workflow TEXT NOT NULL,number INTEGER NOT NULL,
 draft BLOB NOT NULL,outcome BLOB,PRIMARY KEY(session,workflow,number),
 FOREIGN KEY(session,workflow) REFERENCES flow_runs(session,id) ON DELETE CASCADE
) WITHOUT ROWID;
PRAGMA user_version=6;";
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Intent {
    pub number: u16,
    pub call: CallId,
    pub effect: EffectId,
    pub tool: String,
    pub revision: String,
    pub policy_revision: u64,
    pub approval: Option<DecisionId>,
    pub approved: bool,
    pub writes: bool,
    pub created_ms: u64,
    pub approved_payload_hash: Option<String>,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Outcome {
    pub status: Status,
    pub ended_ms: u64,
    pub checkpoint: Option<ArtifactId>,
    pub bytes: usize,
}
#[derive(Serialize, Deserialize, Debug)]
pub struct Summary {
    pub status: Status,
    pub error: Option<Error>,
    pub active_us: u64,
    pub approval_ms: u64,
    pub operations: u64,
    pub data_bytes: usize,
}
#[derive(Serialize, Debug)]
pub struct Step {
    pub intent: Intent,
    pub outcome: Option<Outcome>,
}
#[derive(Serialize, Debug)]
pub struct Receipt {
    pub id: RequestId,
    pub digest: String,
    pub run: RunId,
    pub effect: EffectId,
    pub language: String,
    pub created_ms: u64,
    pub ended_ms: Option<u64>,
    pub state: String,
    pub summary: Option<Summary>,
    pub steps: Vec<Step>,
}
pub struct Journal<'a> {
    store: &'a SqlStore,
    parent: &'a Permit,
    id: RequestId,
}
fn valid_hash(s: &str) -> bool {
    s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit())
}
impl SqlStore {
    pub fn workflow(&self, id: &RequestId) -> Result<Option<Receipt>> {
        let tx = self.db.conn().unchecked_transaction().sql()?;
        self.summary()?;
        let _scratch =
            self.db
                .budget()
                .reserve(Kind::Cache, Some(&self.binding.session_id), 131072)?;
        let mut q=tx.prepare_cached("SELECT digest,run,effect,language,created,ended,state,summary FROM flow_runs WHERE session=? AND id=?").sql()?;
        let mut rows = q.query([self.id(), id.as_str()]).sql()?;
        let Some(r) = rows.next().sql()? else {
            return Ok(None);
        };
        let mut receipt = Receipt {
            id: id.clone(),
            digest: r.get(0).sql()?,
            run: RunId::new(r.get::<_, String>(1).sql()?)?,
            effect: EffectId::new(r.get::<_, String>(2).sql()?)?,
            language: r.get(3).sql()?,
            created_ms: r.get(4).sql()?,
            ended_ms: r.get(5).sql()?,
            state: r.get(6).sql()?,
            summary: r
                .get::<_, Option<Vec<u8>>>(7)
                .sql()?
                .map(|r| decode(&r))
                .transpose()?,
            steps: vec![],
        };
        drop(rows);
        drop(q);
        let mut q=tx.prepare_cached("SELECT draft,outcome FROM flow_steps WHERE session=? AND workflow=? ORDER BY number LIMIT 65").sql()?;
        let mut rows = q.query([self.id(), id.as_str()]).sql()?;
        while let Some(row) = rows.next().sql()? {
            let intent: Intent = decode(&row.get::<_, Vec<u8>>(0).sql()?)?;
            if intent.number as usize != receipt.steps.len() + 1 || intent.number > 64 {
                return Err(Error::Storage);
            }
            let outcome = row
                .get::<_, Option<Vec<u8>>>(1)
                .sql()?
                .map(|b| decode(&b))
                .transpose()?;
            receipt.steps.push(Step { intent, outcome });
        }
        Ok(Some(receipt))
    }
    pub fn start_workflow<'a>(
        &'a self,
        parent: &'a Permit,
        id: RequestId,
        digest: &str,
        language: &str,
        now: u64,
    ) -> Result<Journal<'a>> {
        if !valid_hash(digest)
            || !matches!(language, "rhai" | "structured")
            || self.actor() != parent.actor()
            || self.binding() != parent.binding()
            || parent.call().name != "execute_workflow"
            || parent.call().arguments["workflow_id"] != id.as_str()
        {
            return Err(Error::WrongBinding);
        }
        self.db.require_space(1 << 20)?;
        let tx = self.db.conn().unchecked_transaction().sql()?;
        let info = self.summary()?;
        if info.phase != Phase::Effect || info.effect.as_ref() != Some(parent.effect()) {
            return Err(Error::StaleReply);
        }
        tx.execute("INSERT INTO flow_runs(session,id,digest,run,effect,language,created,state) VALUES(?,?,?,?,?,?,?,'running')",
            params![self.id(),id.as_str(),digest,info.active_run.ok_or(Error::Storage)?.as_str(),parent.effect().as_str(),language,now]).sql()?;
        tx.commit().sql()?;
        Ok(Journal {
            store: self,
            parent,
            id,
        })
    }
    pub(crate) fn interrupt_workflows(&self, tx: &Connection, now: u64) -> Result<()> {
        tx.execute(
            "UPDATE flow_runs SET state='review',ended=? WHERE session=? AND state='running'",
            params![now, self.id()],
        )
        .sql()?;
        Ok(())
    }
}
impl Journal<'_> {
    fn check(&self, tx: &Connection) -> Result<()> {
        let store = self.store;
        if store.summary()?.effect.as_ref() != Some(self.parent.effect()) {
            return Err(Error::StaleReply);
        }
        let ok:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM flow_runs WHERE session=? AND id=? AND effect=? AND state='running')",
            [store.id(),self.id.as_str(),self.parent.effect().as_str()],|r|r.get(0)).sql()?;
        if !ok {
            return Err(Error::StaleReply);
        }
        Ok(())
    }
    pub fn intent(&self, item: &Intent) -> Result<()> {
        if !(1..=64).contains(&item.number)
            || item.tool.len() > 128
            || !valid_hash(&item.revision)
            || item
                .approved_payload_hash
                .as_ref()
                .is_some_and(|s| !valid_hash(s))
            || item.effect.as_str()
                != format!("{}-step-{}", self.parent.effect().as_str(), item.number)
        {
            return Err(Error::InvalidMessage);
        }
        self.store.db.require_space(65536)?;
        let tx = self.store.db.conn().unchecked_transaction().sql()?;
        self.check(&tx)?;
        let changed=tx.execute("INSERT INTO flow_steps(session,workflow,number,draft)
            SELECT ?1,?2,?3,?4 WHERE ?3=coalesce((SELECT max(number) FROM flow_steps WHERE session=?1 AND workflow=?2),0)+1",
            params![self.store.id(),self.id.as_str(),item.number,bounded_json(item,1536)?]).sql()?;
        if changed == 0 {
            return Err(Error::CursorGap);
        }
        tx.commit().sql()
    }
    pub fn finish(&self, number: u16, result: Outcome) -> Result<()> {
        let tx = self.store.db.conn().unchecked_transaction().sql()?;
        self.check(&tx)?;
        if tx.execute("UPDATE flow_steps SET outcome=? WHERE session=? AND workflow=? AND number=? AND outcome IS NULL",
            params![encode(&result)?,self.store.id(),self.id.as_str(),number]).sql()?!=1{return Err(Error::RequestConflict)}
        tx.commit().sql()
    }
    pub fn close(self, summary: Summary, now: u64) -> Result<()> {
        let tx = self.store.db.conn().unchecked_transaction().sql()?;
        self.check(&tx)?;
        let open:bool=tx.query_row("SELECT EXISTS(SELECT 1 FROM flow_steps WHERE session=? AND workflow=? AND outcome IS NULL)",[self.store.id(),self.id.as_str()],|r|r.get(0)).sql()?;
        if open && summary.status != Status::Uncertain {
            return Err(Error::DeliveryUnknown);
        }
        let state = match summary.status {
            Status::Uncertain => "review",
            Status::Success => "complete",
            _ => "stopped",
        };
        tx.execute(
            "UPDATE flow_runs SET state=?,ended=?,summary=? WHERE session=? AND id=?",
            params![
                state,
                now,
                encode(&summary)?,
                self.store.id(),
                self.id.as_str()
            ],
        )
        .sql()?;
        tx.commit().sql()
    }
}
