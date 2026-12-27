//! Atomic aggregate cost reservations, in millionths of one settlement
//! currency. A dropped, dispatched reservation keeps the upper bound charged
//! because an interrupted upload may still incur a bill.
use antigem_contract::{Error, Result};
use serde::Serialize;
use std::sync::{Arc, Mutex};

#[derive(Clone, Copy, Debug, Default, Serialize, PartialEq, Eq)]
pub struct Balance {
    pub limit: Option<u64>,
    pub spent: u64,
    pub reserved: u64,
    pub unpriced: u64,
}
#[derive(Clone)]
pub struct Spend(Arc<Mutex<Balance>>);
pub struct Reservation {
    owner: Spend,
    amount: Option<u64>,
    dispatched: bool,
    settled: bool,
}
impl Spend {
    pub fn new(limit: Option<u64>) -> Self {
        Self(Arc::new(Mutex::new(Balance {
            limit,
            ..Balance::default()
        })))
    }
    pub fn balance(&self) -> Balance {
        *self.0.lock().unwrap_or_else(|e| e.into_inner())
    }
    pub fn reserve(&self, amount: Option<u64>) -> Result<Reservation> {
        let mut state = self.0.lock().unwrap_or_else(|e| e.into_inner());
        let total = state
            .spent
            .checked_add(state.reserved)
            .and_then(|n| n.checked_add(amount.unwrap_or(0)))
            .ok_or(Error::Budget)?;
        if state.limit.is_some_and(|n| amount.is_none() || n < total) {
            return Err(Error::Budget);
        }
        state.reserved += amount.unwrap_or(0);
        Ok(Reservation {
            owner: self.clone(),
            amount,
            dispatched: false,
            settled: false,
        })
    }
}
impl Reservation {
    pub fn dispatch(&mut self) {
        self.dispatched = true
    }
    pub fn settle(mut self, actual: Option<u64>) -> Result<()> {
        self.close(actual)
    }
    fn close(&mut self, actual: Option<u64>) -> Result<()> {
        let mut state = self.owner.0.lock().unwrap_or_else(|e| e.into_inner());
        self.settled = true;
        state.reserved -= self.amount.unwrap_or(0);
        if self.dispatched {
            if let Some(value) = actual.or(self.amount) {
                state.spent = state.spent.saturating_add(value);
                if self.amount.is_some_and(|max| value > max) {
                    return Err(Error::Budget);
                }
            } else {
                state.unpriced = state.unpriced.saturating_add(1)
            }
        }
        Ok(())
    }
}
impl Drop for Reservation {
    fn drop(&mut self) {
        if !self.settled {
            let _ = self.close(None);
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn no_double_spend_and_unknown_delivery() {
        let spend = Spend::new(Some(100));
        assert!(spend.reserve(None).is_err());
        drop(spend.reserve(Some(90)).unwrap());
        let mut a = spend.reserve(Some(80)).unwrap();
        a.dispatch();
        assert!(spend.reserve(Some(21)).is_err());
        a.settle(Some(35)).unwrap();
        let mut b = spend.reserve(Some(65)).unwrap();
        b.dispatch();
        drop(b);
        assert_eq!(
            spend.balance(),
            Balance {
                spent: 100,
                limit: Some(100),
                ..Balance::default()
            }
        );
        assert!(spend.reserve(Some(1)).is_err())
    }
}
