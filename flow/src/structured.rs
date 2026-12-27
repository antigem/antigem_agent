use super::*;
use crate::data::{Transform, apply};

#[derive(Debug, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case", deny_unknown_fields)]
pub enum Step {
    Call {
        tool: String,
        args: Value,
        #[serde(rename = "as")]
        name: String,
        #[serde(default)]
        when: Option<Value>,
    },
    Parallel {
        calls: Vec<Spec>,
        #[serde(rename = "as")]
        name: String,
        #[serde(default)]
        when: Option<Value>,
    },
    Let {
        value: Value,
        #[serde(rename = "as")]
        name: String,
        #[serde(default)]
        when: Option<Value>,
    },
    Require {
        value: Value,
    },
}
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Reference {
    #[serde(rename = "$")]
    name: String,
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    pipe: Vec<Transform>,
}
fn check(value: &Value, seen: &BTreeSet<&str>, depth: u16) -> Result<()> {
    if depth == 0 {
        return Err(Error::TooLarge);
    }
    match value {
        Value::Object(o) if o.contains_key("$") => {
            let r: Reference =
                serde_json::from_value(value.clone()).map_err(|_| Error::InvalidMessage)?;
            if r.pipe.len() > 16
                || !seen.contains(r.name.as_str())
                || r.path
                    .as_ref()
                    .is_some_and(|s| !s.is_empty() && !s.starts_with('/'))
            {
                return Err(Error::InvalidMessage);
            }
        }
        Value::Object(o) => {
            for item in o.values() {
                check(item, seen, depth - 1)?
            }
        }
        Value::Array(a) => {
            for item in a {
                check(item, seen, depth - 1)?
            }
        }
        _ => {}
    }
    Ok(())
}
pub(super) fn validate(steps: &[Step], output: &Value, options: &Resolved) -> Result<()> {
    let mut seen = BTreeSet::new();
    let mut count = 0usize;
    let cap = options.limits;
    for step in steps {
        let verify = |name: &str, args: &Value, parallel: bool| -> Result<()> {
            let access = options.registry.get(name).ok_or(Error::Denied)?;
            if parallel && access.writes() {
                return Err(Error::Denied);
            }
            if !args.is_object() {
                return Err(Error::InvalidMessage);
            }
            check(args, &seen, cap.depth)
        };
        let (name, when) = match step {
            Step::Call {
                tool,
                args,
                name,
                when,
            } => {
                verify(tool, args, false)?;
                count += 1;
                (name, when)
            }
            Step::Parallel { calls, name, when } => {
                if calls.is_empty() || calls.len() > cap.parallel as usize {
                    return Err(Error::Budget);
                }
                for spec in calls {
                    verify(&spec.tool, &spec.args, true)?
                }
                count += calls.len();
                (name, when)
            }
            Step::Let { value, name, when } => {
                check(value, &seen, cap.depth)?;
                (name, when)
            }
            Step::Require { value } => {
                check(value, &seen, cap.depth)?;
                continue;
            }
        };
        if let Some(v) = when {
            check(v, &seen, cap.depth)?
        }
        if count > cap.steps as usize || seen.len() >= cap.variables {
            return Err(Error::Budget);
        }
        if RequestId::new(name.clone()).is_err() || !seen.insert(name.as_str()) {
            return Err(Error::InvalidMessage);
        }
    }
    check(output, &seen, cap.depth)
}
fn resolve(value: Value, env: &BTreeMap<String, Value>, rt: &mut Runtime) -> Result<Value> {
    rt.tick(1)?;
    match value {
        Value::Object(o) if o.contains_key("$") => {
            let r: Reference =
                serde_json::from_value(Value::Object(o)).map_err(|_| Error::InvalidMessage)?;
            let value = env.get(&r.name).ok_or(Error::InvalidMessage)?;
            let selected = if let Some(path) = r.path {
                value.pointer(&path).ok_or(Error::InvalidMessage)?
            } else {
                value
            };
            rt.account(selected)?;
            let mut out = selected.clone();
            for transform in r.pipe {
                out = apply(out, transform, rt)?
            }
            Ok(out)
        }
        Value::Object(o) => {
            let mut map = serde_json::Map::new();
            for (k, v) in o {
                map.insert(k, resolve(v, env, rt)?);
            }
            Ok(Value::Object(map))
        }
        Value::Array(a) => Ok(Value::Array(
            a.into_iter()
                .map(|v| resolve(v, env, rt))
                .collect::<Result<_>>()?,
        )),
        v => Ok(v),
    }
}
fn condition(when: Option<Value>, env: &BTreeMap<String, Value>, rt: &mut Runtime) -> Result<bool> {
    match when {
        Some(v) => resolve(v, env, rt)?.as_bool().ok_or(Error::InvalidMessage),
        None => Ok(true),
    }
}
pub(super) fn execute(steps: Vec<Step>, output: Value, rt: &mut Runtime) -> Result<Value> {
    let mut env = BTreeMap::new();
    for (index, step) in steps.into_iter().enumerate() {
        rt.location = Some((index + 1, 1));
        let (name, value) = match step {
            Step::Call {
                tool,
                args,
                name,
                when,
            } => {
                if !condition(when, &env, rt)? {
                    continue;
                }
                let args = resolve(args, &env, rt)?;
                let value = rt
                    .calls(vec![Spec { tool, args }])?
                    .pop()
                    .ok_or(Error::Interrupted)?;
                (name, value)
            }
            Step::Let { value, name, when } => {
                if !condition(when, &env, rt)? {
                    continue;
                }
                let value = resolve(value, &env, rt)?;
                rt.account(&value)?;
                (name, value)
            }
            Step::Require { value } => {
                if !condition(Some(value), &env, rt)? {
                    return Err(Error::RequestConflict);
                }
                continue;
            }
            Step::Parallel { calls, name, when } => {
                if !condition(when, &env, rt)? {
                    continue;
                }
                let specs = calls
                    .into_iter()
                    .map(|s| {
                        Ok(Spec {
                            tool: s.tool,
                            args: resolve(s.args, &env, rt)?,
                        })
                    })
                    .collect::<Result<Vec<_>>>()?;
                (name, Value::Array(rt.calls(specs)?))
            }
        };
        env.insert(name, value);
    }
    rt.location = None;
    resolve(output, &env, rt)
}
