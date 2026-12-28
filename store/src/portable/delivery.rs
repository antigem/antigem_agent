use super::*;

impl Thread {
    /// Propose only. A dropped preview cannot disclose anything. Reopening
    /// the identical proposal is safe until the first dispatch intent.
    pub fn preview(&self, plan: &Plan) -> Result<Preview> {
        self.db.require_space(128 << 10)?;
        // Let unrelated sessions write during a long selection. SQLite
        // refuses the upgrade if this read snapshot became stale in WAL.
        let tx = self.db.conn().unchecked_transaction().sql()?;
        let status = self.status()?;
        if let Some(id) = &status.pending {
            if id != &plan.nonce {
                return Err(Error::Busy);
            }
            let (stage, stamp) = self.pending(id)?;
            if stage != "proposed" {
                return Err(Error::DeliveryUnknown);
            }
            let rebuilt = self.build(&status, plan)?;
            return if rebuilt.stamp == stamp {
                Ok(rebuilt)
            } else {
                Err(Error::RequestConflict)
            };
        }
        let review = self.build(&status, plan)?;
        if review.manifest.transition == Transition::NewSession {
            self.insert_route(&plan.offer.target, true)?
        }
        tx.execute("INSERT INTO portable_moves(thread,nonce,revision,target,stage,stamp,manifest) VALUES(?,?,?,?,'proposed',?,?)",
            params![self.key(),plan.nonce.as_str(),plan.revision,plan.offer.target.session(),review.stamp,bounded_json(&review.manifest,65536)?]).sql()?;
        tx.execute(
            "UPDATE portable_threads SET pending=? WHERE id=?",
            [plan.nonce.as_str(), self.key()],
        )
        .sql()?;
        tx.commit().sql()?;
        Ok(review)
    }
    fn pending(&self, id: &RequestId) -> Result<(String, String)> {
        self.db.conn().query_row("SELECT stage,stamp FROM portable_moves m JOIN portable_threads t ON t.id=m.thread AND t.pending=m.nonce
            WHERE t.id=? AND t.actor=? AND m.nonce=?",[self.key(),self.actor.as_str(),id.as_str()],|r|Ok((r.get(0)?,r.get(1)?))).sql()
    }
    fn release(&self) -> Result<()> {
        self.db
            .conn()
            .execute(
                "DELETE FROM portable_routes WHERE thread=? AND provisional=1",
                [self.key()],
            )
            .sql()?;
        self.db
            .conn()
            .execute(
                "UPDATE portable_threads SET pending=NULL,revision=revision+1 WHERE id=?",
                [self.key()],
            )
            .sql()?;
        Ok(())
    }
    pub fn decline(&self, id: &RequestId) -> Result<()> {
        let tx = self.write()?;
        if self.pending(id)?.0 != "proposed" {
            return Err(Error::DeliveryUnknown);
        }
        tx.execute(
            "UPDATE portable_moves SET stage='declined' WHERE thread=? AND nonce=?",
            [self.key(), id.as_str()],
        )
        .sql()?;
        self.release()?;
        tx.commit().sql()
    }
    /// Only an owner who accepted the exact visible preview may take this
    /// step. Commit the fence before returning any outbound bytes.
    pub fn dispatch(&self, plan: &Plan, approved: &str) -> Result<Delivery> {
        self.db.require_space(256 << 10)?;
        let tx = self.db.conn().unchecked_transaction().sql()?;
        let (stage, stamp) = self.pending(&plan.nonce)?;
        if stage != "proposed" {
            return Err(Error::DeliveryUnknown);
        }
        if stamp != approved {
            return Err(Error::Denied);
        }
        let preview = self.build(&self.status()?, plan)?;
        if stamp != preview.stamp {
            return Err(Error::RevisionConflict);
        }
        tx.execute(
            "UPDATE portable_moves SET stage='dispatched',prompt=? WHERE thread=? AND nonce=?",
            params![plan.request, self.key(), plan.nonce.as_str()],
        )
        .sql()?;
        tx.execute(
            "INSERT INTO portable_payloads VALUES(?,?,?,?)",
            params![
                self.key(),
                plan.nonce.as_str(),
                plan.revision,
                preview.text.as_bytes()
            ],
        )
        .sql()?;
        tx.execute("DELETE FROM portable_payloads WHERE thread=?1 AND revision NOT IN (SELECT revision FROM portable_payloads WHERE thread=?1 ORDER BY revision DESC LIMIT 8)",[self.key()]).sql()?;
        tx.commit().sql()?;
        Ok(Delivery { preview })
    }
    /// Host observation of the exact target, never a timeout-based guess.
    /// Missing replies stay dispatched and block both retry and switching.
    pub fn observe(&self, observation: &Observation) -> Result<()> {
        let tx = self.write()?;
        let status = self.status()?;
        let id = observation.nonce.as_str();
        let result_hash = hash(observation)?;
        let (raw,stamp,prior,prompt)=tx.query_row(
            "SELECT manifest,stamp,result_hash,prompt FROM portable_moves WHERE thread=? AND nonce=?",
            [self.key(),id], |r|Ok((r.get::<_,Vec<u8>>(0)?,r.get::<_,String>(1)?,r.get::<_,Option<String>>(2)?,r.get::<_,Option<String>>(3)?))).sql()?;
        if let Some(prior) = prior {
            return if prior == result_hash {
                Ok(())
            } else {
                Err(Error::RequestConflict)
            };
        }
        let m: Manifest = decode(&raw)?;
        if m.target != observation.target
            || stamp != observation.stamp
            || status.pending.as_ref() != Some(&observation.nonce)
            || status.tip != m.through
            || status.current.native != m.source
        {
            return Err(Error::StaleReply);
        }
        let prompt = prompt.ok_or(Error::StaleReply)?;
        validate(&self.privacy, &observation.proof)?;
        let stage = match observation.outcome {
            Outcome::QuotaRejected => "quota_rejected",
            Outcome::Rejected => "rejected",
            Outcome::Delivered { partial: true, .. } => "partial",
            Outcome::Delivered { .. } => "delivered",
        };
        if tx.execute("UPDATE portable_moves SET proof=?,stage=?,result_hash=?,prompt=NULL WHERE thread=? AND nonce=? AND stage='dispatched'",
            params![observation.proof.as_str(),stage,result_hash,self.key(),id]).sql()?!=1 {return Err(Error::StaleReply)}
        if let Outcome::Delivered {
            reply,
            share,
            partial,
        } = &observation.outcome
        {
            let store = self.session(&m.target)?;
            tx.execute("UPDATE portable_routes SET native=?,provisional=0,boundary=? WHERE thread=? AND session=?",
                params![encode(&m.target)?,m.boundary,self.key(),store.id()]).sql()?;
            for position in &m.included {
                tx.execute(
                    "INSERT INTO portable_seen VALUES(?,?)",
                    params![store.id(), position],
                )
                .sql()?;
            }
            let mut turn = Turn {
                source: m.target,
                receipt: observation.proof.clone(),
                parts: vec![],
            };
            // Keep the current question and reply as originals. Never import
            // the transferred excerpt into the destination transcript.
            let cap = self.db.budget().policy().history.preview_kib as usize * 1024;
            let retained: bool = tx
                .query_row(
                    "SELECT EXISTS(SELECT 1 FROM portable_payloads WHERE thread=? AND nonce=?)",
                    [self.key(), id],
                    |r| r.get(0),
                )
                .sql()?;
            for (role, text) in [("user", Some(&prompt)), ("assistant", reply.as_ref())] {
                let Some(text) = text else { continue };
                if text.len() > 65536 {
                    return Err(Error::TooLarge);
                }
                if text.trim().is_empty() || self.privacy.require_clean(text).is_err() {
                    turn.parts.push(Part {
                        class: Class::Private,
                        position: None,
                    });
                    continue;
                }
                store.insert_message(&tx, role, text, text.len() as u64, None, None)?;
                let class = if *partial {
                    Class::Partial
                } else if !share || !retained || text.len() > cap {
                    Class::Private
                } else {
                    Class::Text
                };
                turn.parts.push(Part {
                    class,
                    position: Some(store.message_count()?),
                });
            }
            self.append(&store, status.tip + 1, &turn)?;
            tx.execute(
                "UPDATE portable_threads SET active=?,tip=tip+1 WHERE id=?",
                [store.id(), self.key()],
            )
            .sql()?;
        }
        self.release()?;
        tx.commit().sql()
    }
    pub fn moves(&self, after_revision: u64) -> Result<Vec<(u64, RequestId)>> {
        let mut q=self.db.conn().prepare_cached("SELECT m.revision,m.nonce FROM portable_moves m JOIN portable_threads t ON m.thread=t.id WHERE t.id=? AND t.actor=? AND m.revision>? ORDER BY m.revision LIMIT ?").sql()?;
        let mut rows = q
            .query(params![
                self.key(),
                self.actor.as_str(),
                after_revision,
                MAX_PAGE
            ])
            .sql()?;
        let mut page = vec![];
        while let Some(r) = rows.next().sql()? {
            page.push((
                r.get(0).sql()?,
                RequestId::new(r.get::<_, String>(1).sql()?)?,
            ))
        }
        Ok(page)
    }
    pub fn audit(&self, id: &RequestId) -> Result<Audit> {
        let _lease = self.db.budget().reserve(Kind::Stream, None, MIB)?;
        let mut q=self.db.conn().prepare_cached("SELECT m.manifest,m.stamp,m.stage,m.proof,p.body FROM portable_moves m
          JOIN portable_threads t ON m.thread=t.id LEFT JOIN portable_payloads p ON p.thread=m.thread AND p.nonce=m.nonce
          WHERE t.id=? AND t.actor=? AND m.nonce=?").sql()?;
        let mut rows = q
            .query([self.key(), self.actor.as_str(), id.as_str()])
            .sql()?;
        let row = rows.next().sql()?.ok_or(Error::Unavailable)?;
        let manifest = decode(&row.get::<_, Vec<u8>>(0).sql()?)?;
        let bytes: Option<Vec<u8>> = row.get(4).sql()?;
        let text = if let Some(raw) = bytes {
            let text = String::from_utf8(raw).map_err(|_| Error::Storage)?;
            let packet: serde_json::Value = decode(text.as_bytes())?;
            (self.privacy.validate_json(&packet).is_ok()
                && self.privacy.require_clean(&text).is_ok())
            .then_some(text)
        } else {
            None
        };
        Ok(Audit {
            manifest,
            stamp: row.get(1).sql()?,
            stage: row.get(2).sql()?,
            proof: row
                .get::<_, Option<String>>(3)
                .sql()?
                .map(RequestId::new)
                .transpose()?,
            text,
            _lease,
        })
    }
    pub fn purge_payloads(&self) -> Result<usize> {
        self.db.conn().execute("DELETE FROM portable_payloads WHERE thread=?1 AND EXISTS(SELECT 1 FROM portable_threads WHERE id=?1 AND actor=?2)",[self.key(),self.actor.as_str()]).sql()
    }
}
