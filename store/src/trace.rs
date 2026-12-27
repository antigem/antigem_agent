//! Separate, opt-in inspector retention. Traces never participate in prompt
//! construction, normal exports, queue recovery or forked conversations.
use super::*;
use antigem_engine::Frame;
use antigem_engine::SessionStore;
use antigem_providers::{plan::Plan, privacy::Privacy};
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};
fn epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
#[derive(Debug, Serialize)]
pub struct Trace {
    pub position: u64,
    pub operation: RequestId,
    pub time: u64,
    pub kind: String,
    pub record: Value,
}
pub(crate) const TABLE:&str="CREATE TABLE inspector(position INTEGER PRIMARY KEY,session TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE, operation TEXT NOT NULL, time INTEGER NOT NULL, kind TEXT NOT NULL,data BLOB NOT NULL);
CREATE INDEX inspector_session ON inspector(session,position);
CREATE INDEX inspector_time ON inspector(time);";
impl Database {
    pub fn expire_traces(&self) -> Result<u64> {
        let policy = self.budget().policy().disk;
        let cutoff = if policy.trace_mib == 0 {
            epoch()
        } else {
            epoch().saturating_sub(policy.trace_ttl_s)
        };
        let removed = self
            .conn()
            .execute("DELETE FROM inspector WHERE time<=?", [cutoff])
            .sql()?;
        Ok(removed as u64)
    }
}
impl SqlStore {
    fn capture(&self, id: &RequestId, kind: &str, bytes: &[u8]) -> Result<()> {
        let disk = self.budget().policy().disk;
        if disk.trace_mib == 0 {
            return Ok(());
        }
        let limit = disk.trace_mib * MIB;
        if bytes.len() > MAX_MESSAGE || bytes.len() as u64 + 512 > limit {
            return Err(Error::Budget);
        }
        let tx = self.db.conn().unchecked_transaction().sql()?;
        self.summary()?;
        self.db.expire_traces()?;
        tx.execute(
            "INSERT INTO inspector(session,operation,time,kind,data) VALUES(?,?,?,?,?)",
            params![self.id(), id.as_str(), epoch(), kind, bytes],
        )
        .sql()?;
        let mut used: u64 = tx
            .query_row(
                "SELECT coalesce(sum(length(data)+512),0) FROM inspector",
                [],
                |r| r.get(0),
            )
            .sql()?;
        while used > limit {
            let n: u64 = tx
                .query_row(
                    "SELECT length(data)+512 FROM inspector ORDER BY position LIMIT 1",
                    [],
                    |r| r.get(0),
                )
                .sql()?;
            tx.execute(
                "DELETE FROM inspector WHERE position=(SELECT min(position) FROM inspector)",
                [],
            )
            .sql()?;
            used = used.saturating_sub(n);
        }
        tx.commit().sql()
    }
    pub fn trace_plan(&self, id: &RequestId, plan: &Plan) -> Result<()> {
        if plan.manifest().operation == antigem_providers::editor::OperationKind::Side {
            return Err(Error::Denied);
        }
        if self.budget().policy().disk.trace_mib == 0 {
            return Ok(());
        }
        let m = plan.manifest();
        if self.binding.account != m.account
            || self.binding.provider != m.provider
            || self.binding.profile != m.profile
            || m.grant_generation != self.binding.owner_generation
        {
            return Err(Error::WrongBinding);
        }
        let _lease = self
            .budget()
            .reserve(Kind::Cache, None, MAX_MESSAGE as u64 * 2)?;
        let bytes = bounded_json(plan, MAX_MESSAGE)
            .or_else(|_| encode(&json!({"manifest":m,"raw":"omitted for size"})))?;
        self.capture(id, "request", &bytes)
    }
    pub fn trace_frame(&self, id: &RequestId, frame: &Frame, privacy: &Privacy) -> Result<()> {
        if self.budget().policy().disk.trace_mib == 0 {
            return Ok(());
        }
        let _lease = self
            .budget()
            .reserve(Kind::Cache, None, MAX_MESSAGE as u64 * 2)?;
        // Only decoded public content. Tool arguments and provider-private blocks
        // are excluded since their source may still be awaiting a policy decision.
        let safe = match frame {
            Frame::Text(text) => json!({"text":privacy.clean(text)}),
            Frame::Calls(calls) => json!({"calls":calls.len()}),
            Frame::Draft { .. } => return Ok(()),
            _ => json!(frame),
        };
        self.capture(id, "response", &encode(&safe)?)
    }
    pub fn traces(&self, after: u64) -> Result<Vec<Trace>> {
        self.summary()?;
        let disk = self.budget().policy().disk;
        if disk.trace_mib == 0 {
            return Ok(vec![]);
        }
        let mut q=self.db.conn().prepare("SELECT position,operation,time,kind,data FROM inspector WHERE session=? AND position>? AND time>? ORDER BY position LIMIT 50").sql()?;
        let mut rows = q
            .query(params![
                self.id(),
                after,
                epoch().saturating_sub(disk.trace_ttl_s)
            ])
            .sql()?;
        let mut left = MAX_MESSAGE;
        let mut result = vec![];
        while let Some(r) = rows.next().sql()? {
            let bytes: Vec<u8> = r.get(4).sql()?;
            if bytes.len() + 256 > left && !result.is_empty() {
                break;
            }
            left = left.saturating_sub(bytes.len() + 256);
            result.push(Trace {
                position: r.get(0).sql()?,
                operation: RequestId::new(r.get::<_, String>(1).sql()?)?,
                time: r.get(2).sql()?,
                kind: r.get(3).sql()?,
                record: decode(&bytes)?,
            });
        }
        Ok(result)
    }
    pub fn purge_traces(&self) -> Result<usize> {
        self.summary()?;
        self.db
            .conn()
            .execute("DELETE FROM inspector WHERE session=?", [self.id()])
            .sql()
    }
}
