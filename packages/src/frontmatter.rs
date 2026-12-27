use super::*;
use yaml_rust2::parser::{Event, Parser};

/// Consume a single YAML document with bounded depth, fields and scalars.
/// Reject duplicate keys, explicit tags, anchors and aliases before expansion.
fn yaml(text: &str) -> Result<Value> {
    let mut parser = Parser::new_from_str(text);
    let mut events = vec![];
    loop {
        let (event, _) = parser.next_token().map_err(|_| Error::InvalidMessage)?;
        if matches!(event, Event::StreamEnd) {
            break;
        }
        if events.len() >= 512 {
            return Err(Error::TooLarge);
        }
        if !matches!(event, Event::StreamStart) {
            events.push(event)
        }
    }
    fn one(event: Event, items: &mut std::vec::IntoIter<Event>, depth: usize) -> Result<Value> {
        if depth > 8 {
            return Err(Error::TooLarge);
        }
        match event {
            Event::Scalar(value, _, 0, None) => Ok(Value::String(value)),
            Event::MappingStart(0, None) => {
                let mut fields = serde_json::Map::new();
                loop {
                    let name = match items.next() {
                        Some(Event::MappingEnd) => break,
                        Some(Event::Scalar(key, _, 0, None))
                            if key != "<<" && !key.is_empty() && key.len() <= 128 =>
                        {
                            key
                        }
                        _ => return Err(Error::InvalidMessage),
                    };
                    let value = one(items.next().ok_or(Error::InvalidMessage)?, items, depth + 1)?;
                    if fields.insert(name, value).is_some() {
                        return Err(Error::RequestConflict);
                    }
                }
                Ok(Value::Object(fields))
            }
            Event::SequenceStart(0, None) => {
                let mut values = vec![];
                loop {
                    let event = items.next().ok_or(Error::InvalidMessage)?;
                    if matches!(event, Event::SequenceEnd) {
                        break;
                    }
                    values.push(one(event, items, depth + 1)?);
                }
                Ok(Value::Array(values))
            }
            _ => Err(Error::Denied),
        }
    }
    let mut events = events.into_iter();
    if events.next() != Some(Event::DocumentStart) {
        return Err(Error::InvalidMessage);
    }
    let data = one(events.next().ok_or(Error::InvalidMessage)?, &mut events, 0)?;
    if !data.is_object() || events.next() != Some(Event::DocumentEnd) || events.next().is_some() {
        return Err(Error::InvalidMessage);
    }
    Ok(data)
}
pub(crate) fn parse(text: &str, required: bool) -> Result<(Value, &str)> {
    let Some(rest) = text.strip_prefix("---\n") else {
        if required {
            return Err(Error::InvalidMessage);
        }
        return Ok((json!({}), text));
    };
    let (header, body) = rest.split_once("\n---\n").ok_or(Error::InvalidMessage)?;
    if header.len() > MAX_FRONTMATTER {
        return Err(Error::TooLarge);
    }
    let data = yaml(header)?;
    if body.trim().is_empty() {
        return Err(Error::InvalidMessage);
    }
    Ok((data, body))
}
pub(crate) fn skill(meta: &Value, path: &str) -> Result<(String, String)> {
    let name = meta["name"].as_str().ok_or(Error::InvalidMessage)?;
    let description = meta["description"].as_str().ok_or(Error::InvalidMessage)?;
    if !super::inspect::slug(name)
        || description.trim().is_empty()
        || description.chars().count() > 1024
        || path
            .rsplit_once('/')
            .is_some_and(|(parent, _)| parent.rsplit('/').next() != Some(name))
        || meta
            .get("compatibility")
            .is_some_and(|v| v.as_str().is_none_or(|s| s.chars().count() > 500))
    {
        return Err(Error::InvalidMessage);
    }
    Ok((name.into(), description.into()))
}
