//! Compare exact application payloads including their original ordering.
//! The report contains offsets and public segment names only.
use super::*;
use antigem_providers::{
    editor::{OperationKind, Units},
    payload::Payload,
    plan::Plan,
};
use std::time::Instant;
pub struct Prefix {
    scope: String,
    body: Payload,
}
#[derive(Debug, Serialize)]
pub struct Comparison {
    pub estimate_only: bool,
    pub identical_bytes: usize,
    pub previous_bytes: usize,
    pub current_bytes: usize,
    pub first_changed: Option<String>,
    pub compatible_binding: bool,
}
#[derive(Debug, Serialize)]
pub struct Observation {
    pub simulated: bool,
    pub reported: Option<Units>,
    pub cost_micros: Option<u64>,
    pub first_byte_ms: Option<u64>,
}
pub struct Timing {
    start: Instant,
    first_byte: Option<u64>,
}
impl Default for Timing {
    fn default() -> Self {
        Self {
            start: Instant::now(),
            first_byte: None,
        }
    }
}
impl Timing {
    pub fn received(&mut self) {
        self.first_byte
            .get_or_insert(self.start.elapsed().as_millis() as u64);
    }
    pub fn finish(
        self,
        reported: Option<Units>,
        cost_micros: Option<u64>,
        simulated: bool,
    ) -> Observation {
        Observation {
            simulated,
            reported,
            cost_micros,
            first_byte_ms: self.first_byte,
        }
    }
}
impl Prefix {
    pub fn capture(plan: &Plan) -> Result<Self> {
        let m = plan.manifest();
        if plan.is_service() || m.operation == OperationKind::Side {
            return Err(Error::Denied);
        }
        let scope = digest(encode(&(
            plan.endpoint(),
            plan.scope(),
            plan.version(),
            &m.account,
            &m.provider,
            &m.profile,
            m.dialect,
            &m.model,
            m.operation,
            m.grant_generation,
            plan.headers(),
        ))?);
        Ok(Self {
            scope,
            body: plan.payload().clone(),
        })
    }
    pub fn compare(&self, next: &Self) -> Result<Comparison> {
        let compatible_binding = self.scope == next.scope;
        let previous_bytes = self.body.len();
        let current_bytes = next.body.len();
        let common = previous_bytes.min(current_bytes);
        let mut left = [0u8; 4096];
        let mut right = [0u8; 4096];
        let mut same = 0;
        let mut cursor = Cursor::default();
        while same < common {
            let n = (common - same)
                .min(left.len())
                .min(self.body.chunk())
                .min(next.body.chunk());
            self.body.read(same, &mut left[..n])?;
            next.body.read(same, &mut right[..n])?;
            let matched = left[..n]
                .iter()
                .zip(&right[..n])
                .take_while(|(a, b)| a == b)
                .count();
            for &b in &right[..matched] {
                cursor.advance(b)
            }
            same += matched;
            if matched < n {
                break;
            }
        }
        let changed = if !compatible_binding {
            Some("route, account, authorization or model".into())
        } else if previous_bytes == current_bytes && same == common {
            None
        } else {
            Some(cursor.label())
        };
        Ok(Comparison {
            estimate_only: true,
            identical_bytes: same,
            previous_bytes,
            current_bytes,
            first_changed: changed,
            compatible_binding,
        })
    }
}
// The provider builder emits object envelopes. Scan only the top-level keys and
// item separators in the common prefix. Never materialize signed content.
#[derive(Default)]
struct Cursor {
    depth: usize,
    in_string: bool,
    escaped: bool,
    reading_key: bool,
    key: Vec<u8>,
    index: usize,
    array: bool,
}
impl Cursor {
    fn advance(&mut self, b: u8) {
        if self.in_string {
            if std::mem::take(&mut self.escaped) {
                return;
            }
            match b {
                b'\\' => self.escaped = true,
                b'"' => self.in_string = false,
                _ if self.reading_key && self.key.len() < 32 => self.key.push(b),
                _ => {}
            }
            return;
        }
        match b {
            b'"' => self.in_string = true,
            b'{' | b'[' => {
                self.depth += 1;
                if self.depth == 1 {
                    self.reading_key = true
                }
                if self.depth == 2 {
                    self.array = b == b'['
                }
            }
            b']' | b'}' => self.depth = self.depth.saturating_sub(1),
            b':' if self.depth == 1 => self.reading_key = false,
            b',' if self.depth == 1 => {
                self.reading_key = true;
                self.key.clear();
                self.index = 0;
                self.array = false;
            }
            b',' if self.depth == 2 && self.array => self.index += 1,
            _ => {}
        }
    }
    fn label(&self) -> String {
        let name = match self.key.as_slice() {
            b"tools" | b"toolConfig" => "tool definitions",
            b"system" | b"systemInstruction" => "instructions",
            b"messages" | b"input" | b"contents" => "message",
            b"model" => "model",
            _ => "request settings",
        };
        if self.array {
            format!("{name}[{}]", self.index)
        } else {
            name.into()
        }
    }
}
