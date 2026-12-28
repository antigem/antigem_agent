use super::*;
use antigem_providers::plan::Plan;
/// The foreground and side panels join the tree only if delegation was
/// explicitly configured. No text or provider body enters this meter.
pub struct Cost {
    engine: Coordinator,
    key: Id,
    uploaded: bool,
    closed: bool,
}
impl Cost {
    pub fn start(c: &Coordinator, category: Category, plan: &Plan) -> Result<Self> {
        let key = Id::new(random_id("charge")?)?;
        let m = plan.manifest();
        if m.pricing
            .as_ref()
            .is_some_and(|p| p.currency != c.config().limits.currency)
        {
            return Err(Error::Budget);
        }
        c.reserve(&key, category, m.reserved_micros, false, now())?;
        Ok(Self {
            engine: c.clone(),
            key,
            uploaded: false,
            closed: false,
        })
    }
    pub fn observe(&mut self, n: &Notice) -> Result<()> {
        match n {
            Notice::Started { number, .. } => {
                self.engine.attempted(&self.key, *number > 1, now())?
            }
            Notice::Progress(Stage::Upload) if !self.uploaded => {
                self.engine.uploaded(&self.key, now())?;
                self.uploaded = true;
            }
            _ => {}
        }
        Ok(())
    }
    #[cfg(feature = "media")]
    pub fn image(mut self, receipt: &antigem_store::MediaReceipt) -> Result<()> {
        let (input, output) = receipt.usage.unwrap_or_default();
        let cost = if !self.uploaded {
            None
        } else if let Some(n) = receipt.charged_micros {
            Some(Charge::Reported(n))
        } else if receipt.state == antigem_store::MediaState::Complete {
            Some(Charge::Estimated(receipt.amount_micros))
        } else {
            Some(Charge::Unknown(None))
        };
        self.engine.settle(&self.key, cost, input, output)?;
        self.closed = true;
        Ok(())
    }
    pub fn close(mut self, cost: Option<u64>, input: u64, output: u64) -> Result<()> {
        self.engine.settle(
            &self.key,
            cost.filter(|_| self.uploaded).map(Charge::Estimated),
            input,
            output,
        )?;
        self.closed = true;
        Ok(())
    }
}
impl Drop for Cost {
    fn drop(&mut self) {
        if !self.closed {
            let _ = self.engine.settle(&self.key, None, 0, 0);
        }
    }
}
