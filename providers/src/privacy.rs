//! No raw provider errors in diagnostics. Registered secrets are matched before
//! the built-in heuristics. Strict callers can block instead of substituting.
use antigem_contract::{Error, Result};
use regex_lite::Regex;
use std::sync::OnceLock;
use zeroize::Zeroizing;

#[derive(Default, Clone)]
pub struct Privacy {
    exact: Vec<Zeroizing<String>>,
}
impl Privacy {
    pub fn register(&mut self, value: String) -> Result<()> {
        let value = Zeroizing::new(value);
        if value.is_empty()
            || value.len() > 8192
            || value.chars().any(char::is_control)
            || self.exact.len() >= 128
        {
            return Err(Error::InvalidMessage);
        }
        self.exact.push(value);
        self.exact.sort_by_key(|s| std::cmp::Reverse(s.len()));
        Ok(())
    }
    pub fn clean(&self, input: &str) -> String {
        static SENSITIVE: OnceLock<Regex> = OnceLock::new();
        let rule=SENSITIVE.get_or_init(||Regex::new(r#"(?i)(?:authorization|proxy-authorization|cookie|x-api-key|api[_-]?key|password|access[_-]?token|secret)["']?\s*[:=][^\r\n]*|bearer[ \t]+[^\s]+|(?:sk-|ghp_|github_pat_|AKIA)[A-Za-z0-9_-]{8,}"#).unwrap());
        let mut text: String = input
            .chars()
            .filter(|&c| {
                (!c.is_control() || matches!(c, '\n' | '\t'))
                    && !matches!(c,'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
            })
            .collect();
        if text.contains("PRIVATE KEY-----") {
            return "[redacted private key]".into();
        }
        for s in &self.exact {
            text = text.replace(s.as_str(), "[redacted]")
        }
        rule.replace_all(&text, "[redacted]").into_owned()
    }
    pub fn require_clean(&self, s: &str) -> Result<()> {
        if self.clean(s) != s {
            Err(Error::Denied)
        } else {
            Ok(())
        }
    }
    pub fn validate_json(&self, value: &serde_json::Value) -> Result<()> {
        use serde_json::Value;
        match value {
            Value::Array(a) => {
                for item in a {
                    self.validate_json(item)?
                }
            }
            Value::Object(o) => {
                for (k, v) in o {
                    self.require_clean(k)?;
                    if matches!(
                        k.to_ascii_lowercase().as_str(),
                        "authorization"
                            | "api_key"
                            | "password"
                            | "access_token"
                            | "x-api-key"
                            | "cookie"
                            | "secret"
                    ) {
                        return Err(Error::Denied);
                    }
                    self.validate_json(v)?;
                }
            }
            Value::String(s) => self.require_clean(s)?,
            _ => {}
        }
        Ok(())
    }
}
