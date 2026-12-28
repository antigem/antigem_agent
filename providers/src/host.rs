//! Host-supplied HTTP prototype. The native side owns account injection
//! and socket cancellation. The Rust owner validates identity and framing.
use crate::{
    chat::Batch,
    plan::{Authorized, Plan},
    privacy::Privacy,
    wire::decode::Decoder,
};
use antigem_contract::*;

pub struct HostExchange {
    plan: Authorized,
    attempt: AttemptId,
    generation: u64,
    decoder: Option<Decoder>,
    next: usize,
    received_headers: bool,
    offset: u64,
}
impl HostExchange {
    pub fn open(
        plan: Authorized,
        id: AttemptId,
        generation: u64,
        now: u64,
        privacy: Privacy,
    ) -> Result<Self> {
        let p = plan.plan();
        p.check(generation, now)?;
        let decoder = Decoder::for_plan(p, privacy);
        Ok(Self {
            plan,
            attempt: id,
            generation,
            decoder: Some(decoder),
            next: 0,
            received_headers: false,
            offset: 0,
        })
    }
    pub fn plan(&self) -> &Plan {
        self.plan.plan()
    }
    fn check(&self, id: &AttemptId, generation: u64) -> Result<()> {
        if self.attempt != *id || self.generation != generation || self.decoder.is_none() {
            return Err(Error::StaleReply);
        }
        Ok(())
    }
    pub fn upload(
        &mut self,
        id: &AttemptId,
        generation: u64,
        offset: usize,
        buf: &mut [u8],
    ) -> Result<usize> {
        self.check(id, generation)?;
        if self.next != offset || self.received_headers || buf.is_empty() {
            return Err(Error::CursorGap);
        }
        let payload = self.plan().payload();
        let len = buf.len().min(payload.chunk()).min(payload.len() - offset);
        payload.read(offset, &mut buf[..len])?;
        self.next += len;
        Ok(len)
    }
    pub fn headers(&mut self, id: &AttemptId, generation: u64, status: u16) -> Result<()> {
        self.check(id, generation)?;
        if self.received_headers {
            return Err(Error::StaleReply);
        }
        if status != 200 || self.next != self.plan().payload().len() {
            self.cancel();
            return Err(Error::DeliveryUnknown);
        }
        self.received_headers = true;
        Ok(())
    }
    pub fn receive(
        &mut self,
        id: &AttemptId,
        generation: u64,
        offset: u64,
        bytes: &[u8],
    ) -> Result<Batch> {
        self.check(id, generation)?;
        if !self.received_headers || self.offset != offset {
            return Err(Error::CursorGap);
        }
        if bytes.len() > MAX_MESSAGE {
            return Err(Error::TooLarge);
        }
        let out = self
            .decoder
            .as_mut()
            .ok_or(Error::StaleReply)?
            .feed(bytes)?;
        self.offset += bytes.len() as u64;
        Ok(out)
    }
    pub fn finish(&mut self, id: &AttemptId, generation: u64) -> Result<Batch> {
        Ok(self.finish_with_details(id, generation)?.batch)
    }
    pub fn finish_with_details(
        &mut self,
        id: &AttemptId,
        generation: u64,
    ) -> Result<crate::wire::decode::Decoded> {
        self.check(id, generation)?;
        self.decoder
            .take()
            .ok_or(Error::StaleReply)?
            .finish_with_details()
    }
    pub fn cancel(&mut self) {
        self.decoder = None;
    }
}
