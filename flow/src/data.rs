//! Typed, deterministic operations on bounded, owned data. The two language
//! front ends share these functions and the same allocation meter.
use super::*;

pub(crate) fn weight(v: &Value, depth: u16, left: usize) -> Result<usize> {
    fn take(n: &mut usize, used: usize) -> Result<()> {
        *n = n.checked_sub(used).ok_or(Error::Budget)?;
        Ok(())
    }
    fn visit(v: &Value, depth: u16, left: &mut usize) -> Result<()> {
        if depth == 0 {
            return Err(Error::TooLarge);
        }
        take(left, 64)?;
        match v {
            Value::String(s) => take(left, s.capacity())?,
            Value::Array(a) => {
                for item in a {
                    visit(item, depth - 1, left)?
                }
            }
            Value::Object(o) => {
                for (k, v) in o {
                    take(left, 128 + k.len())?;
                    visit(v, depth - 1, left)?
                }
            }
            _ => {}
        }
        Ok(())
    }
    let mut remain = left;
    visit(v, depth, &mut remain)?;
    Ok(left - remain)
}
#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Transform {
    Get { path: String },
    Project { key: String },
    Filter { key: String, equals: Value },
    Suffix { key: String, suffix: String },
    Unique,
    Take { count: usize },
    Length,
    Sum,
    Equals { value: Value },
    Join { separator: String },
}
pub(crate) fn apply(mut input: Value, op: Transform, rt: &mut Runtime) -> Result<Value> {
    rt.tick(1)?;
    let out = match op {
        Transform::Get { path } => input
            .pointer_mut(&path)
            .ok_or(Error::InvalidMessage)?
            .take(),
        Transform::Length => json!(match input {
            Value::Array(a) => a.len(),
            Value::Object(o) => o.len(),
            Value::String(s) => s.chars().count(),
            _ => return Err(Error::InvalidMessage),
        }),
        Transform::Equals { value } => Value::Bool(value == input),
        other => {
            let Value::Array(mut array) = input else {
                return Err(Error::InvalidMessage);
            };
            rt.tick(array.len() as u64)?;
            match other {
                Transform::Project { key } => {
                    for v in &mut array {
                        let field = v.get_mut(&key).ok_or(Error::InvalidMessage)?.take();
                        *v = field
                    }
                }
                Transform::Filter { key, equals } => array.retain(|v| v.get(&key) == Some(&equals)),
                Transform::Suffix { key, suffix } => {
                    array.retain(|v| v[&key].as_str().is_some_and(|s| s.ends_with(&suffix)))
                }
                Transform::Unique => {
                    let mut seen = BTreeSet::new();
                    array.retain(|v| match v {
                        Value::String(s) => seen.insert((0, s.clone())),
                        Value::Number(n) => seen.insert((1, n.to_string())),
                        Value::Bool(v) => seen.insert((2, v.to_string())),
                        _ => true,
                    });
                    if array
                        .iter()
                        .any(|v| v.is_null() || v.is_object() || v.is_array())
                    {
                        return Err(Error::InvalidMessage);
                    }
                }
                Transform::Take { count } => array.truncate(count),
                Transform::Sum => {
                    let mut total = 0i64;
                    for v in array {
                        total = total
                            .checked_add(v.as_i64().ok_or(Error::InvalidMessage)?)
                            .ok_or(Error::TooLarge)?
                    }
                    let value = json!(total);
                    rt.account(&value)?;
                    return Ok(value);
                }
                Transform::Join { separator } => {
                    let mut text = String::new();
                    for (index, value) in array.iter().enumerate() {
                        let part = value.as_str().ok_or(Error::InvalidMessage)?;
                        let sep = if index == 0 { "" } else { &separator };
                        if text.len() + part.len() + sep.len() > rt.cap().string_bytes {
                            return Err(Error::TooLarge);
                        }
                        text.push_str(sep);
                        text.push_str(part);
                    }
                    let value = Value::String(text);
                    rt.account(&value)?;
                    return Ok(value);
                }
                _ => return Err(Error::InvalidMessage),
            }
            Value::Array(array)
        }
    };
    rt.account(&out)?;
    Ok(out)
}
