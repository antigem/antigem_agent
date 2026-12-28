use super::*;

#[derive(Clone, Debug, Serialize)]
pub struct Choice {
    pub value: String,
    pub name: String,
}
#[derive(Clone, Debug, Serialize)]
pub struct OptionSpec {
    pub id: String,
    pub name: String,
    pub category: Option<String>,
    pub current: Value,
    pub choices: Vec<Choice>,
}
impl OptionSpec {
    pub fn accepts(&self, value: &Value) -> bool {
        if self.current.is_boolean() {
            return value.is_boolean();
        }
        self.choices.iter().any(|c| value == &c.value)
    }
}
fn choice(items: &mut Vec<Choice>, v: &Value, key: &str) -> Result<()> {
    let value = field(v, key, 256)?;
    if items.len() >= 256 || items.iter().any(|c| c.value == value) {
        return Err(Error::Protocol);
    }
    items.push(Choice {
        value: value.into(),
        name: field(v, "name", 512)?.into(),
    });
    Ok(())
}
pub(super) fn parse(body: &Value, guard: &Privacy) -> Result<Vec<OptionSpec>> {
    let mut out = vec![];
    if let Some(items) = body.get("configOptions").filter(|v| !v.is_null()) {
        let items = items.as_array().ok_or(Error::Protocol)?;
        if items.len() > 64 {
            return Err(Error::Budget);
        }
        for item in items {
            let id = field(item, "id", 128)?;
            if out.iter().any(|p: &OptionSpec| p.id == id) {
                return Err(Error::Protocol);
            }
            let mut options = vec![];
            match item["type"].as_str() {
                Some("boolean") if item["currentValue"].is_boolean() => {}
                Some("boolean") => return Err(Error::Protocol),
                Some("select") => {
                    if !item["currentValue"].is_string() {
                        return Err(Error::Protocol);
                    }
                    for group in item["options"].as_array().ok_or(Error::Protocol)? {
                        if let Some(choices) = group["options"].as_array() {
                            for c in choices {
                                choice(&mut options, c, "value")?
                            }
                        } else {
                            choice(&mut options, group, "value")?
                        }
                    }
                }
                _ => continue,
            }
            let option = OptionSpec {
                id: id.into(),
                name: field(item, "name", 512)?.into(),
                category: item["category"].as_str().map(str::to_owned),
                current: item["currentValue"].clone(),
                choices: options,
            };
            if !option.accepts(&option.current) {
                return Err(Error::Protocol);
            }
            out.push(option);
        }
    }
    if out.is_empty() && body["modes"].is_object() {
        let modes = &body["modes"];
        let mut choices = vec![];
        for item in modes["availableModes"].as_array().ok_or(Error::Protocol)? {
            choice(&mut choices, item, "id")?
        }
        let option = OptionSpec {
            id: "mode".into(),
            name: "Mode".into(),
            category: Some("mode".into()),
            current: modes["currentModeId"].clone(),
            choices,
        };
        if !option.current.is_string() || !option.accepts(&option.current) {
            return Err(Error::Protocol);
        }
        out.push(option)
    }
    bounded_json(&out, 65536)?;
    guard.validate_json(&json!(out))?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn typed_controls_do_not_accept_ambiguous_advertisements() {
        let choice = json!({"value":"basic","name":"Basic"});
        let entry = json!({"id":"mode","name":"Mode","type":"select","currentValue":"basic","options":[choice]});
        let guard = Privacy::default();
        assert!(parse(&json!({"configOptions":[entry,entry]}), &guard).is_err());
        for bad in [
            json!({"currentValue":true,"options":[]}),
            json!({"currentValue":"missing"}),
            json!({"options":[choice,choice]}),
            json!({"type":"boolean","currentValue":"true"}),
        ] {
            let mut item = entry.clone();
            item.as_object_mut()
                .unwrap()
                .extend(bad.as_object().unwrap().clone());
            assert!(parse(&json!({"configOptions":[item]}), &guard).is_err());
        }
        let options=parse(&json!({"modes":{"currentModeId":"review","availableModes":[{"id":"review","name":"Review"}]}}),&guard).unwrap();
        assert!(options[0].accepts(&json!("review")) && !options[0].accepts(&json!(false)));
    }
}
