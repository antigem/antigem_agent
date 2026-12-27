use super::*;
use antigem_providers::catalog::{CheckedUpdate, Shard};
use sha2::{Digest, Sha256};

pub(super) const SCHEMA3:&str="
CREATE TABLE catalog_shards(source TEXT NOT NULL, revision INTEGER NOT NULL, provider TEXT NOT NULL, data BLOB NOT NULL, PRIMARY KEY(source,revision,provider)) WITHOUT ROWID;
CREATE TABLE catalog_head(source TEXT PRIMARY KEY, current INTEGER NOT NULL, previous INTEGER NOT NULL, high INTEGER NOT NULL) WITHOUT ROWID;
CREATE TABLE catalog_origin(source TEXT NOT NULL,revision INTEGER NOT NULL,digest TEXT NOT NULL,license TEXT NOT NULL, PRIMARY KEY(source,revision)) WITHOUT ROWID;
PRAGMA user_version=3;";

#[derive(Serialize)]
pub struct UpdateReview {
    pub digest: String,
    pub source: ProviderId,
    pub from: u64,
    pub revision: u64,
    pub providers: usize,
    pub changed_routes: Vec<ProviderId>,
    pub removed: Vec<ProviderId>,
}
impl Database {
    pub fn catalog_revision(&self, source: &ProviderId) -> Result<u64> {
        Ok(self
            .conn()
            .query_row(
                "SELECT current FROM catalog_head WHERE source=?",
                [source.as_str()],
                |row| row.get(0),
            )
            .optional()
            .sql()?
            .unwrap_or(0))
    }
    pub fn provider(&self, source: &ProviderId, id: &ProviderId) -> Result<Shard> {
        let _lease = self
            .budget()
            .reserve(Kind::Cache, None, MAX_MESSAGE as u64 * 3)?;
        let data:Vec<u8>=self.conn().query_row("SELECT data FROM catalog_shards JOIN catalog_head USING(source) WHERE source=? AND revision=current AND provider=?",
           [source.as_str(),id.as_str()],|r|r.get(0)).sql()?;
        let shard: Shard = decode(&data)?;
        if shard.provider != *id {
            return Err(Error::Storage);
        }
        shard.validate()?;
        Ok(shard)
    }
    pub fn inspect_catalog(&self, bytes: &[u8]) -> Result<UpdateReview> {
        let checked = CheckedUpdate::read(bytes)?;
        let source = &checked.data.source;
        let mut changed_routes = vec![];
        let mut removed = vec![];
        let mut stmt=self.conn().prepare("SELECT provider,data FROM catalog_shards JOIN catalog_head USING(source) WHERE source=? AND current=revision LIMIT 513").sql()?;
        let mut rows = stmt.query([source.as_str()]).sql()?;
        while let Some(row) = rows.next().sql()? {
            let provider = ProviderId::new(row.get::<_, String>(0).sql()?)?;
            let old: Shard = decode(&row.get::<_, Vec<u8>>(1).sql()?)?;
            match checked.data.shards.iter().find(|s| s.provider == provider) {
                Some(s)
                    if old.endpoint != s.endpoint
                        || old.auth != s.auth
                        || old.models != s.models =>
                {
                    changed_routes.push(provider)
                }
                None => removed.push(provider),
                _ => {}
            }
        }
        Ok(UpdateReview {
            digest: format!("{:x}", Sha256::digest(bytes)),
            source: source.clone(),
            from: self.catalog_revision(source)?,
            revision: checked.data.revision,
            providers: checked.data.shards.len(),
            changed_routes,
            removed,
        })
    }
    /// Trust comes from the owner's separately authenticated digest. Inspecting
    /// a file or reading a digest from its own contents confers no authority.
    pub fn install_catalog(
        &self,
        bytes: &[u8],
        trusted_sha256: &str,
        expected_revision: u64,
    ) -> Result<()> {
        if format!("{:x}", Sha256::digest(bytes)) != trusted_sha256 {
            return Err(Error::Denied);
        }
        self.require_space(bytes.len() as u64 * 3)?;
        let checked = CheckedUpdate::read(bytes)?;
        let update = &checked.data;
        let source = update.source.as_str();
        let tx = self.conn().unchecked_transaction().sql()?;
        let (current, high): (u64, u64) = tx
            .query_row(
                "SELECT current,high FROM catalog_head WHERE source=?",
                [source],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .sql()?
            .unwrap_or_default();
        if current != expected_revision || update.revision <= high {
            return Err(Error::RevisionConflict);
        }
        for s in &update.shards {
            tx.execute(
                "INSERT INTO catalog_shards VALUES(?,?,?,?)",
                params![source, update.revision, s.provider.as_str(), encode(s)?],
            )
            .sql()?;
        }
        tx.execute(
            "INSERT INTO catalog_origin VALUES(?,?,?,?)",
            params![source, update.revision, trusted_sha256, update.license],
        )
        .sql()?;
        tx.execute(
            "INSERT OR REPLACE INTO catalog_head VALUES(?,?,?,?)",
            params![source, update.revision, current, update.revision],
        )
        .sql()?;
        tx.execute(
            "DELETE FROM catalog_shards WHERE source=? AND revision NOT IN (?,?)",
            params![source, update.revision, current],
        )
        .sql()?;
        tx.commit().sql()
    }
    pub fn rollback_catalog(&self, source: &ProviderId, expected: u64) -> Result<u64> {
        let tx = self.conn().unchecked_transaction().sql()?;
        if tx.execute("UPDATE catalog_head SET current=previous,previous=0 WHERE source=? AND current=? AND current>0",params![source.as_str(),expected]).sql()?!=1{return Err(Error::RevisionConflict)}
        let revision = self.catalog_revision(source)?;
        tx.commit().sql()?;
        Ok(revision)
    }
}
