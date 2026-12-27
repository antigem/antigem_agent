//! Scoped media job reservations. Receipts and artifact references survive
//! interrupted network responses. Inputs, base64 and prompts do not enter here.
use super::*;
pub(super) const MIGRATE: &str = "
CREATE TABLE media_jobs(session TEXT NOT NULL REFERENCES sessions(id) ON DELETE CASCADE,
 request TEXT NOT NULL,revision INTEGER NOT NULL,receipt BLOB NOT NULL,
 PRIMARY KEY(session,request)) WITHOUT ROWID;
PRAGMA user_version=4;";
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaState {
    Reserved,
    Sent,
    Pending,
    Complete,
    Cancelled,
    Review,
    Failed,
}
#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MediaReceipt {
    pub request: RequestId,
    pub revision: u64,
    pub profile: String,
    pub model: String,
    pub profile_revision: u64,
    pub route_hash: String,
    pub amount_micros: u64,
    pub currency: String,
    pub state: MediaState,
    pub provider_job: Option<RequestId>,
    pub receipt: Option<RequestId>,
    pub charged_micros: Option<u64>,
    pub billed: bool,
    pub attempts: u16,
    pub polls: u16,
    pub usage: Option<(u64, u64)>,
    pub outputs: Vec<ArtifactId>,
}
impl SqlStore {
    pub fn media_job(&self, id: &RequestId) -> Result<Option<MediaReceipt>> {
        self.summary()?;
        self.db
            .conn()
            .query_row(
                "SELECT receipt FROM media_jobs WHERE session=? AND request=?",
                [self.id(), id.as_str()],
                |r| r.get::<_, Vec<u8>>(0),
            )
            .optional()
            .sql()?
            .map(|raw| decode(&raw))
            .transpose()
    }
    pub fn reserve_media(&self, job: &MediaReceipt) -> Result<()> {
        if job.state != MediaState::Reserved
            || job.revision != 1
            || !job.outputs.is_empty()
            || job.billed
        {
            return Err(Error::InvalidMessage);
        }
        self.db.require_space(MIB)?;
        let tx = self.db.conn().unchecked_transaction().sql()?;
        self.summary()?;
        tx.execute(
            "INSERT INTO media_jobs VALUES(?,?,?,?)",
            params![self.id(), job.request.as_str(), job.revision, encode(job)?],
        )
        .sql()?;
        tx.commit().sql()
    }
    pub fn update_media(&self, job: &mut MediaReceipt) -> Result<()> {
        let tx = self.db.conn().unchecked_transaction().sql()?;
        let old = self.media_job(&job.request)?.ok_or(Error::Unavailable)?;
        if old.revision != job.revision
            || old.model != job.model
            || old.route_hash != job.route_hash
            || old.profile != job.profile
            || old.profile_revision != job.profile_revision
            || old.amount_micros != job.amount_micros
            || old.currency != job.currency
            || old.billed && !job.billed
            || old.attempts > job.attempts
            || old.polls > job.polls
            || old.charged_micros.is_some() && old.charged_micros != job.charged_micros
            || old.provider_job.is_some() && old.provider_job != job.provider_job
            || old.receipt.is_some() && old.receipt != job.receipt
            || !job.outputs.starts_with(&old.outputs)
            || matches!(old.state, MediaState::Complete | MediaState::Failed)
            || job.state == MediaState::Reserved
            || job.state == MediaState::Sent
                && !matches!(old.state, MediaState::Reserved | MediaState::Sent)
        {
            return Err(Error::RevisionConflict);
        }
        for id in job.outputs.iter().skip(old.outputs.len()) {
            let artifact = self.artifact(id)?;
            self.insert_message(&tx, "tool", "", artifact.bytes, Some(id), None)?;
        }
        let mut new = job.clone();
        new.revision = new.revision.checked_add(1).ok_or(Error::Storage)?;
        let n=tx.execute("UPDATE media_jobs SET revision=?,receipt=? WHERE session=? AND request=? AND revision=?",
            params![new.revision,encode(&new)?,self.id(),job.request.as_str(),old.revision]).sql()?;
        if n != 1 {
            return Err(Error::RevisionConflict);
        }
        tx.commit().sql()?;
        *job = new;
        Ok(())
    }
    pub fn artifact_hash(&self, id: &ArtifactId) -> Result<String> {
        self.artifact(id)?;
        self.db.conn().query_row("SELECT hash FROM artifacts JOIN refs ON id=artifact WHERE artifact=? AND session=?",[id.as_str(),self.id()],|r|r.get(0)).sql()
    }
}
