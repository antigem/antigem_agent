//! Owner-readable recovery export. This is not a restorable database or a
//! provider request. Never render individual deltas before checking a message.
use super::*;
use antigem_providers::privacy::Privacy;
use std::io::Write;

const OMIT: &str = "[content omitted]";
impl SqlStore {
    /// Stream one consistent snapshot of the original private history.
    /// Tools, pending decisions, artifacts and protected content have labels
    /// only. Keep this output private even when every built-in check passes.
    pub fn transcript(&self, mut out: impl Write, privacy: &Privacy) -> Result<()> {
        let _lease =
            self.db
                .budget()
                .reserve(Kind::Stream, Some(&self.binding.session_id), 3 * MIB)?;
        let tx = self.db.conn().unchecked_transaction().sql()?;
        let status = self.summary()?;
        let write =
            |out: &mut dyn Write, line: &str| writeln!(out, "{line}").map_err(|_| Error::Storage);
        write(&mut out, "AntiGem Agent | Private conversation history")?;
        write(
            &mut out,
            "Read-only record. This file cannot resume or authorize any work.",
        )?;
        write(
            &mut out,
            &format!(
                "Session {} | Event {} | {:?} | Queued {}",
                privacy.clean(self.id()),
                status.cursor,
                status.phase,
                status.queued
            ),
        )?;
        if status.phase != Phase::Idle || status.queued != 0 {
            write(
                &mut out,
                "Inspect unfinished work in the original store before taking any action.",
            )?;
        }
        let mut rows = tx
            .prepare_cached(
                "SELECT position,role,bytes,first_seq,last_seq,artifact IS NOT NULL,
             CASE WHEN bytes<=?2 AND role IN ('user','assistant','note') AND artifact IS NULL
              THEN preview ELSE '' END FROM messages WHERE session=?1 ORDER BY position",
            )
            .sql()?;
        let mut cursor = rows.query(params![self.id(), MAX_MESSAGE]).sql()?;
        let mut chunks = tx
            .prepare_cached(
                "SELECT body FROM events WHERE session=? AND seq BETWEEN ? AND ? ORDER BY seq",
            )
            .sql()?;
        let mut end = 0;
        while let Some(row) = cursor.next().sql()? {
            let position: u64 = row.get(0).sql()?;
            if position != end + 1 {
                return Err(Error::CursorGap);
            }
            end = position;
            let role: String = row.get(1).sql()?;
            let size: u64 = row.get(2).sql()?;
            let first: Option<u64> = row.get(3).sql()?;
            let last: Option<u64> = row.get(4).sql()?;
            let artifact: bool = row.get(5).sql()?;
            let mut text: String = row.get(6).sql()?;
            let label = match role.as_str() {
                "user" => "User",
                "assistant" => "Assistant",
                "note" => "Note",
                _ => "Activity",
            };
            let mut partial = false;
            if let Some(start) = first {
                if label == "Assistant" {
                    let complete: bool = tx
                        .query_row(
                            "SELECT coalesce((SELECT last_seq>=?2 AND completed_ms IS NOT NULL
                         FROM context_turns WHERE session=?1 AND first_seq<=?2
                         ORDER BY first_seq DESC LIMIT 1),0)",
                            params![self.id(), start],
                            |r| r.get(0),
                        )
                        .sql()?;
                    partial = !complete;
                }
                if !artifact
                    && size <= MAX_MESSAGE as u64
                    && text.len() as u64 != size
                    && matches!(label, "User" | "Assistant")
                {
                    text.clear();
                    let mut parts = chunks
                        .query(params![self.id(), start, last.unwrap_or(start)])
                        .sql()?;
                    while let Some(part) = parts.next().sql()? {
                        let event: Event = decode(&part.get::<_, Vec<u8>>(0).sql()?)?;
                        let chunk = match (label, event.data) {
                            ("User", Data::TurnAccepted { text })
                            | ("Assistant", Data::TextDelta { text }) => text,
                            _ => continue,
                        };
                        if text.len() + chunk.len() > size as usize {
                            return Err(Error::Storage);
                        }
                        text.push_str(&chunk);
                    }
                }
            }
            let state = if partial { " (incomplete)" } else { "" };
            write(&mut out, &format!("\n[{position}] {label}{state}"))?;
            let content = if artifact || label == "Activity" {
                OMIT
            } else if size > MAX_MESSAGE as u64 {
                "[message exceeds readable export limit]"
            } else if text.len() as u64 != size {
                "[incomplete stored message]"
            } else if privacy.require_clean(&text).is_err() {
                "[withheld by privacy filter]"
            } else {
                &text
            };
            // Indentation keeps a body from impersonating the next header.
            for line in content.split('\n') {
                writeln!(out, "    {line}").map_err(|_| Error::Storage)?;
            }
        }
        write(&mut out, &format!("\nEnd of history | {end} entries"))?;
        out.flush().map_err(|_| Error::Storage)?;
        drop(cursor);
        drop((rows, chunks));
        tx.commit().sql()
    }
}
