//! A private, non-Send interpreter only exists on its worker. No standard
//! packages, file access, network, print, import, eval, callbacks or host objects.
use super::*;
use crate::data::{Transform, apply};
use rhai::{Array, Dynamic, Engine, EvalAltResult as Eval, INT, ImmutableString, Map, Position};
use std::{cell::RefCell, rc::Rc};

type Shared = Rc<RefCell<Runtime>>;
type Native = std::result::Result<Dynamic, Box<Eval>>;
// Compound results are immutable and cheap to duplicate. Unwrapping one
// charges its expanded size before cloning any payload.
#[derive(Clone)]
struct Data(Rc<Value>);
fn wrap(v: Value) -> Result<Dynamic> {
    Ok(match v {
        Value::Null => Dynamic::UNIT,
        Value::Bool(b) => Dynamic::from_bool(b),
        Value::Number(n) => Dynamic::from_int(n.as_i64().ok_or(Error::InvalidMessage)?),
        Value::String(s) => Dynamic::from(s),
        value => Dynamic::from(Data(Rc::new(value))),
    })
}
fn unwrap(v: Dynamic, rt: &mut Runtime, depth: u16) -> Result<Value> {
    rt.tick(1)?;
    if depth == 0 {
        return Err(Error::TooLarge);
    }
    if v.is_unit() {
        return Ok(Value::Null);
    }
    if v.is::<Data>() {
        let data = v.cast::<Data>().0;
        rt.account(&data)?;
        return Ok(Rc::try_unwrap(data).unwrap_or_else(|v| (*v).clone()));
    }
    if v.is::<INT>() {
        return Ok(json!(v.cast::<INT>()));
    }
    if v.is::<bool>() {
        return Ok(json!(v.cast::<bool>()));
    }
    if v.is::<ImmutableString>() {
        return Ok(Value::String(
            v.into_string().map_err(|_| Error::InvalidMessage)?,
        ));
    }
    if v.is::<Map>() {
        let mut result = serde_json::Map::new();
        for (key, item) in v.cast::<Map>() {
            if key.len() > 256 {
                return Err(Error::InvalidMessage);
            }
            result.insert(key.to_string(), unwrap(item, rt, depth - 1)?);
        }
        return Ok(Value::Object(result));
    }
    if v.is::<Array>() {
        let values = v
            .cast::<Array>()
            .into_iter()
            .map(|item| unwrap(item, rt, depth - 1))
            .collect::<Result<Vec<_>>>()?;
        return Ok(Value::Array(values));
    }
    Err(Error::InvalidMessage)
}
fn run(state: &Shared, op: impl FnOnce(&mut Runtime) -> Result<Value>) -> Native {
    let mut rt = state.borrow_mut();
    match rt.check().and_then(|_| op(&mut rt)).and_then(wrap) {
        Ok(value) => Ok(value),
        Err(error) => {
            rt.failed = Some(error);
            Err(Box::new(Eval::ErrorTerminated(
                Dynamic::UNIT,
                Position::NONE,
            )))
        }
    }
}
fn transform(state: &Shared, v: Dynamic, op: Transform) -> Native {
    run(state, |rt| {
        let value = unwrap(v, rt, rt.cap().depth)?;
        apply(value, op, rt)
    })
}
fn engine(state: &Shared) -> Engine {
    let cap = state.borrow().cap();
    let mut e = Engine::new_raw();
    e.set_max_operations(cap.operations)
        .set_max_variables(cap.variables)
        .set_max_expr_depths(cap.depth as usize)
        .set_max_string_size(cap.string_bytes)
        .set_max_array_size(cap.items)
        .set_max_map_size(cap.items)
        .set_allow_shadowing(false)
        .set_strict_variables(true)
        .set_allow_statement_expression(false)
        .set_allow_loop_expressions(false)
        .set_max_strings_interned(64);
    for word in [
        "call",
        "eval",
        "import",
        "export",
        "share",
        "fn",
        "try",
        "catch",
        "throw",
        "print",
        "debug",
        "Fn",
        "this",
        "is_def_fn",
        "is_def_var",
        "type_of",
        "curry",
        "global",
    ] {
        e.disable_symbol(word);
    }
    let rt = state.clone();
    e.on_progress(move |_| {
        let mut rt = rt.borrow_mut();
        if let Err(err) = rt.tick(1) {
            rt.failed = Some(err);
            return Some(Dynamic::UNIT);
        }
        None
    });
    let rt = state.clone();
    e.register_fn("tool", move |name: ImmutableString, args: Map| -> Native {
        run(&rt, |rt| {
            let fields = unwrap(Dynamic::from_map(args), rt, rt.cap().depth)?;
            rt.calls(vec![Spec {
                tool: name.into(),
                args: fields,
            }])?
            .pop()
            .ok_or(Error::Interrupted)
        })
    });
    let rt = state.clone();
    e.register_fn("parallel", move |items: Array| -> Native {
        run(&rt, |rt| {
            if items.len() > rt.cap().parallel as usize {
                return Err(Error::Budget);
            }
            let mut specs = vec![];
            for item in items {
                let value = unwrap(item, rt, rt.cap().depth)?;
                specs.push(serde_json::from_value(value).map_err(|_| Error::InvalidMessage)?)
            }
            Ok(Value::Array(rt.calls(specs)?))
        })
    });
    let rt = state.clone();
    e.register_fn("get", move |v: Dynamic, path: ImmutableString| {
        transform(&rt, v, Transform::Get { path: path.into() })
    });
    let rt = state.clone();
    e.register_fn("project", move |v: Dynamic, k: ImmutableString| {
        transform(&rt, v, Transform::Project { key: k.into() })
    });
    let rt = state.clone();
    e.register_fn(
        "suffix",
        move |v: Dynamic, k: ImmutableString, s: ImmutableString| {
            transform(
                &rt,
                v,
                Transform::Suffix {
                    key: k.into(),
                    suffix: s.into(),
                },
            )
        },
    );
    let rt = state.clone();
    e.register_fn(
        "filter",
        move |v: Dynamic, k: ImmutableString, test: Dynamic| {
            run(&rt, |rt| {
                let equals = unwrap(test, rt, rt.cap().depth)?;
                let input = unwrap(v, rt, rt.cap().depth)?;
                apply(
                    input,
                    Transform::Filter {
                        key: k.into(),
                        equals,
                    },
                    rt,
                )
            })
        },
    );
    let rt = state.clone();
    e.register_fn("take", move |v: Dynamic, count: INT| -> Native {
        run(&rt, |rt| {
            let input = unwrap(v, rt, rt.cap().depth)?;
            apply(
                input,
                Transform::Take {
                    count: usize::try_from(count).map_err(|_| Error::InvalidMessage)?,
                },
                rt,
            )
        })
    });
    let rt = state.clone();
    e.register_fn("unique", move |v: Dynamic| {
        transform(&rt, v, Transform::Unique)
    });
    let rt = state.clone();
    e.register_fn("length", move |v: Dynamic| {
        transform(&rt, v, Transform::Length)
    });
    let rt = state.clone();
    e.register_fn("sum", move |v: Dynamic| transform(&rt, v, Transform::Sum));
    let rt = state.clone();
    e.register_fn("join", move |v: Dynamic, separator: ImmutableString| {
        transform(
            &rt,
            v,
            Transform::Join {
                separator: separator.into(),
            },
        )
    });
    let rt = state.clone();
    e.register_fn("require", move |test: bool| {
        run(&rt, |_| {
            if test {
                Ok(Value::Null)
            } else {
                Err(Error::RequestConflict)
            }
        })
    });
    e
}
fn location(pos: Position) -> Option<(usize, usize)> {
    pos.line().map(|l| (l, pos.position().unwrap_or(1)))
}
pub(super) fn execute(source: String, state: &Shared) -> Result<Value> {
    preflight(&source, state.borrow().cap())?;
    let e = engine(state);
    let ast = e.compile(&source).map_err(|e| {
        state.borrow_mut().location = location(e.position());
        Error::InvalidMessage
    })?;
    inspect(&ast, state)?;
    let out = e.eval_ast::<Dynamic>(&ast).map_err(|e| {
        let mut rt = state.borrow_mut();
        rt.location = location(e.position());
        rt.failed.unwrap_or(match *e {
            Eval::ErrorTooManyOperations(..)
            | Eval::ErrorDataTooLarge(..)
            | Eval::ErrorTooManyVariables(..) => Error::Budget,
            Eval::ErrorFunctionNotFound(..) => Error::Unsupported,
            _ => Error::InvalidMessage,
        })
    })?;
    let mut rt = state.borrow_mut();
    let depth = rt.cap().depth;
    unwrap(out, &mut rt, depth)
}

/// Inspect the complete tree before the first call. No bytecode or variables
/// are cached across workflows. Operator calls use the raw engine's checked
/// integer/boolean operations, with no arbitrary method dispatch.
fn inspect(ast: &rhai::AST, state: &Shared) -> Result<()> {
    use rhai::{ASTNode, Expr, Stmt};
    let mut rt = state.borrow_mut();
    let cap = rt.cap();
    let mut count = 0usize;
    let mut error = Error::Denied;
    let good = ast.walk(&mut |path| {
        let Some(node) = path.last() else {
            return false;
        };
        count += 1;
        let legal = if count > cap.compiled_nodes || path.len() > cap.depth as usize + 2 {
            error = Error::Budget;
            false
        } else {
            match node {
                ASTNode::Stmt(Stmt::FnCall(f, ..)) | ASTNode::Expr(Expr::FnCall(f, ..)) => {
                    matches!(
                        f.name.as_str(),
                        "tool"
                            | "parallel"
                            | "get"
                            | "project"
                            | "suffix"
                            | "filter"
                            | "take"
                            | "unique"
                            | "length"
                            | "sum"
                            | "join"
                            | "require"
                            | "+"
                            | "-"
                            | "*"
                            | "/"
                            | "%"
                            | "<"
                            | ">"
                            | "=="
                            | "!="
                            | ">="
                            | "<="
                            | "!"
                    ) && f.args.len() <= 4
                }
                ASTNode::Stmt(Stmt::Assignment(expr)) => matches!(expr.1.lhs, Expr::Variable(..)),
                ASTNode::Stmt(
                    Stmt::Noop(..)
                    | Stmt::If(..)
                    | Stmt::While(..)
                    | Stmt::Do(..)
                    | Stmt::Var(..)
                    | Stmt::Block(..)
                    | Stmt::Expr(..)
                    | Stmt::BreakLoop(..)
                    | Stmt::Return(..),
                ) => true,
                ASTNode::Expr(
                    Expr::BoolConstant(..)
                    | Expr::IntegerConstant(..)
                    | Expr::StringConstant(..)
                    | Expr::Array(..)
                    | Expr::Map(..)
                    | Expr::Unit(..)
                    | Expr::Variable(..)
                    | Expr::And(..)
                    | Expr::Or(..),
                ) => true,
                _ => false,
            }
        };
        if !legal {
            rt.location = location(node.position())
        }
        legal
    });
    if !good {
        return Err(error);
    }
    rt.tick(count as u64)
}

/// Bound parser work before the AST check, including deep left-associated
/// expressions. The small dialect accepts ordinary strings and line comments.
fn preflight(source: &str, limits: Limits) -> Result<()> {
    let mut nested = 0usize;
    let mut in_string = false;
    let mut escaped = false;
    let mut comment = false;
    let mut tokens = 0usize;
    let mut operators = 0usize;
    let mut word = false;
    let mut bytes = source.bytes().peekable();
    while let Some(b) = bytes.next() {
        if comment {
            comment = b != b'\n';
            continue;
        }
        if in_string {
            if std::mem::take(&mut escaped) {
                continue;
            }
            if b == b'\\' {
                escaped = true
            }
            if b == b'"' {
                in_string = false
            }
            continue;
        }
        if b == b'/' && bytes.peek() == Some(&b'/') {
            comment = true;
            continue;
        }
        if matches!(b, b'\'' | 0x60) || b == b'/' && bytes.peek() == Some(&b'*') || !b.is_ascii() {
            return Err(Error::Unsupported);
        }
        let in_word = b.is_ascii_alphanumeric() || b == b'_';
        if !b.is_ascii_whitespace() && (!word || !in_word) {
            tokens += 1
        }
        word = in_word;
        match b {
            b'"' => in_string = true,
            b'(' | b'[' | b'{' => nested += 1,
            b')' | b']' | b'}' => nested = nested.checked_sub(1).ok_or(Error::InvalidMessage)?,
            b';' => operators = 0,
            b'+' | b'-' | b'*' | b'/' | b'%' | b'<' | b'>' | b'!' | b'&' | b'|' | b'=' | b'.'
            | b'^' => operators += 1,
            _ => {}
        }
        if tokens > limits.compiled_nodes * 4 || nested > limits.depth as usize || operators > 64 {
            return Err(Error::Budget);
        }
    }
    if nested != 0 || in_string {
        return Err(Error::InvalidMessage);
    }
    Ok(())
}
