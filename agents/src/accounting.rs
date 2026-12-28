//! Currency amounts are integer millionths of the configured currency.
//! A held ceiling includes retries and future tool continuations. A posted
//! usage report consumes the same hold, never a second reservation.
use super::*;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Main,
    Child,
    Side,
    Summary,
    Memory,
    Image,
    Embedding,
    Title,
    Hook,
}
#[derive(Debug, Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
pub struct Usage {
    pub requests: u32,
    pub attempts: u32,
    pub uploads: u32,
    pub tools: u32,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub reported: u64,
    pub estimated: u64,
    pub uncertain: u64,
    pub unpriced: u32,
    pub reserved: u64,
    pub unpriced_reserved: u32,
}
impl Usage {
    pub fn committed(&self) -> u64 {
        self.reported
            .saturating_add(self.estimated)
            .saturating_add(self.uncertain)
    }
    pub fn allocated(&self) -> u64 {
        self.committed().saturating_add(self.reserved)
    }
    fn reserve(&mut self, quote: Option<u64>, cap: Option<u64>) -> Result<()> {
        let required = self
            .allocated()
            .checked_add(quote.unwrap_or(0))
            .ok_or(Error::Budget)?;
        if cap.is_some_and(|n| quote.is_none() || required > n) {
            return Err(Error::Budget);
        }
        self.reserved += quote.unwrap_or(0);
        self.unpriced_reserved += u32::from(quote.is_none());
        Ok(())
    }
    fn post(&mut self, charge: Charge, portion: u64) {
        self.reserved -= portion;
        match charge {
            Charge::Reported(n) => self.reported = self.reported.saturating_add(n),
            Charge::Estimated(n) => self.estimated = self.estimated.saturating_add(n),
            Charge::Unknown(Some(n)) => self.uncertain = self.uncertain.saturating_add(n),
            Charge::Unknown(None) => self.unpriced += 1,
        }
    }
    fn release(&mut self, n: u64, unpriced: bool) {
        self.reserved -= n;
        self.unpriced_reserved -= u32::from(unpriced);
    }
}
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Charge {
    Reported(u64),
    Estimated(u64),
    Unknown(Option<u64>),
}
impl Charge {
    fn amount(self) -> Option<u64> {
        match self {
            Self::Reported(n) | Self::Estimated(n) => Some(n),
            Self::Unknown(n) => n,
        }
    }
}
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Totals {
    pub currency: String,
    pub limit_micros: Option<u64>,
    pub all: Usage,
    pub categories: BTreeMap<Category, Usage>,
    pub routes: BTreeMap<Id, Usage>,
    pub exceeded: bool,
}
impl Totals {
    pub fn remaining(&self) -> Option<u64> {
        self.limit_micros
            .map(|n| n.saturating_sub(self.all.allocated()))
    }
    fn each(&mut self, c: Category, t: Option<&Id>, mut f: impl FnMut(&mut Usage)) {
        f(&mut self.all);
        f(self.categories.entry(c).or_default());
        if let Some(route) = t {
            f(self.routes.entry(route.clone()).or_default())
        }
    }
}
#[derive(Debug, Clone, Serialize, Deserialize)]
pub(crate) struct Meter {
    pub category: Category,
    pub route: Option<Id>,
    pub usage: Usage,
    pub pending: bool,
    pub pending_quote: Option<u64>,
}
impl Meter {
    pub fn hold(
        totals: &mut Totals,
        limits: &Limits,
        category: Category,
        route: Option<(&Id, &Target)>,
        quote: Option<u64>,
    ) -> Result<Self> {
        if totals.exceeded {
            return Err(Error::Budget);
        }
        let priority = if category == Category::Main {
            0
        } else {
            limits.interactive_reserve
        };
        let mut usage = Usage::default();
        usage.reserve(quote, None)?;
        totals.all.reserve(
            quote,
            limits.limit_micros.map(|n| n.saturating_sub(priority)),
        )?;
        totals
            .categories
            .entry(category)
            .or_default()
            .reserve(quote, None)?;
        if let Some((id, target)) = route {
            totals
                .routes
                .entry(id.clone())
                .or_default()
                .reserve(quote, target.max_micros)?;
        }
        Ok(Self {
            category,
            route: route.map(|(id, _)| id.clone()),
            usage,
            pending: false,
            pending_quote: None,
        })
    }
    pub(crate) fn each(&mut self, t: &mut Totals, mut f: impl FnMut(&mut Usage)) {
        t.each(self.category, self.route.as_ref(), &mut f);
        f(&mut self.usage)
    }
    pub fn attempt(&mut self, t: &mut Totals, limits: &Limits, retry: bool) -> Result<()> {
        if self.pending {
            return Err(Error::DeliveryUnknown);
        }
        if t.exceeded || t.all.attempts >= limits.max_attempts {
            return Err(Error::Budget);
        }
        self.each(t, |u| {
            u.attempts += 1;
            u.requests += u32::from(!retry)
        });
        Ok(())
    }
    pub fn upload(&mut self, t: &mut Totals, amount: Option<u64>) -> Result<()> {
        if self.pending || self.usage.attempts <= self.usage.uploads {
            return Err(Error::RequestConflict);
        }
        if t.exceeded
            || self.usage.unpriced_reserved == 0 && amount.is_none_or(|q| q > self.usage.reserved)
        {
            return Err(Error::Budget);
        }
        self.pending = true;
        self.pending_quote = amount;
        self.each(t, |u| u.uploads += 1);
        Ok(())
    }
    pub fn settle(
        &mut self,
        t: &mut Totals,
        charge: Charge,
        input: u64,
        output: u64,
    ) -> Result<()> {
        if !self.pending {
            return Err(Error::StaleReply);
        }
        let value = if matches!(charge, Charge::Unknown(_)) {
            Charge::Unknown(self.pending_quote)
        } else {
            charge
        };
        let n = value.amount().unwrap_or(0);
        if self.pending_quote.is_some_and(|max| n > max) {
            t.exceeded = true
        }
        let portion = self.usage.reserved.min(n);
        self.each(t, |u| {
            u.post(value, portion);
            u.input_tokens = u.input_tokens.saturating_add(input);
            u.output_tokens = u.output_tokens.saturating_add(output);
        });
        self.pending = false;
        self.pending_quote = None;
        Ok(())
    }
    pub fn release(&mut self, t: &mut Totals) -> Result<()> {
        if self.pending {
            return Err(Error::DeliveryUnknown);
        }
        let n = self.usage.reserved;
        let unknown = self.usage.unpriced_reserved != 0;
        self.each(t, |u| u.release(n, unknown));
        Ok(())
    }
}
