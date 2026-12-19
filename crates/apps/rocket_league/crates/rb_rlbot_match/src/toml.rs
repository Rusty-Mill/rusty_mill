//! The TOML subset RLBot's config files use: `[table]`, `[[array of tables]]`, bare keys, basic and
//! literal strings, integers, floats, booleans, and single-line arrays of those. Anything else
//! (inline tables, dotted or quoted keys, multi-line strings or arrays, dates) is a syntax error,
//! never a silent misread.

use crate::error::ConfigError;
use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Value {
    Str(String),
    Int(i64),
    Float(f64),
    Bool(bool),
    Array(Vec<Value>),
}

pub(crate) type Table = BTreeMap<String, Value>;

/// Tables by dotted name (root keys under `""`), and arrays of tables by name.
#[derive(Debug, Default)]
pub(crate) struct Doc {
    pub tables: BTreeMap<String, Table>,
    pub arrays: BTreeMap<String, Vec<Table>>,
}

impl Doc {
    /// Known sections must be of the stated kind: a `[[match]]` is not a `[match]`.
    pub fn expect_kinds(&self, tables: &[&str], arrays: &[&str]) -> Result<(), ConfigError> {
        let wrong = |name: &str, want: &str| ConfigError::Invalid {
            section: name.into(),
            key: "section",
            msg: format!("must be written as {want}"),
        };
        if let Some(t) = tables.iter().find(|t| self.arrays.contains_key(**t)) {
            return Err(wrong(t, &format!("[{t}], not [[{t}]]")));
        }
        if let Some(a) = arrays.iter().find(|a| self.tables.contains_key(**a)) {
            return Err(wrong(a, &format!("[[{a}]], not [{a}]")));
        }
        Ok(())
    }
}

enum Cur {
    Table(String),
    Array(String),
}

pub(crate) fn parse(src: &str) -> Result<Doc, ConfigError> {
    let mut doc = Doc::default();
    doc.tables.insert(String::new(), Table::new());
    let mut cur = Cur::Table(String::new());
    for (i, raw) in src.lines().enumerate() {
        let err = |msg: &str| ConfigError::Syntax {
            line: i + 1,
            msg: msg.to_string(),
        };
        let line = strip_comment(raw).trim();
        if line.is_empty() {
            continue;
        }
        if let Some(h) = line.strip_prefix("[[") {
            let name = header(h.strip_suffix("]]").ok_or_else(|| err("unclosed `[[`"))?)
                .map_err(|m| err(&m))?;
            if doc.tables.contains_key(&name) || scalar_at(&doc, &name) {
                return Err(err(&format!(
                    "`{name}` is already defined as a different kind"
                )));
            }
            doc.arrays
                .entry(name.clone())
                .or_default()
                .push(Table::new());
            cur = Cur::Array(name);
        } else if let Some(h) = line.strip_prefix('[') {
            let name = header(h.strip_suffix(']').ok_or_else(|| err("unclosed `[`"))?)
                .map_err(|m| err(&m))?;
            if doc.tables.contains_key(&name)
                || doc.arrays.contains_key(&name)
                || scalar_at(&doc, &name)
            {
                return Err(err(&format!(
                    "`{name}` defined twice or as a different kind"
                )));
            }
            doc.tables.insert(name.clone(), Table::new());
            cur = Cur::Table(name);
        } else {
            let (k, v) = line
                .split_once('=')
                .ok_or_else(|| err("expected `key = value`"))?;
            let key = bare_key(k.trim()).map_err(|m| err(&m))?;
            let val = value(v.trim()).map_err(|m| err(&m))?;
            if let Cur::Table(n) = &cur {
                let child = if n.is_empty() {
                    key.clone()
                } else {
                    format!("{n}.{key}")
                };
                if doc.tables.contains_key(&child) || doc.arrays.contains_key(&child) {
                    return Err(err(&format!("key `{key}` clashes with table [{child}]")));
                }
            }
            let table = match &cur {
                Cur::Table(n) => doc.tables.get_mut(n),
                Cur::Array(n) => doc.arrays.get_mut(n).and_then(|a| a.last_mut()),
            };
            let table = table.ok_or_else(|| err("no current table"))?;
            if table.insert(key.clone(), val).is_some() {
                return Err(err(&format!("duplicate key `{key}`")));
            }
        }
    }
    Ok(doc)
}

/// Is `name` (dotted) already a plain key in its parent table?
fn scalar_at(doc: &Doc, name: &str) -> bool {
    let (parent, key) = name.rsplit_once('.').unwrap_or(("", name));
    doc.tables.get(parent).is_some_and(|t| t.contains_key(key))
}

/// Cut a trailing `# comment`, ignoring `#` inside strings.
fn strip_comment(line: &str) -> &str {
    let (mut quote, mut escaped) = (None::<char>, false);
    for (i, c) in line.char_indices() {
        match quote {
            Some(q) if q == '"' && escaped => escaped = false,
            Some('"') if c == '\\' => escaped = true,
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '#' => return &line[..i],
            None => {}
        }
    }
    line
}

fn bare_key(k: &str) -> Result<String, String> {
    let ok = !k.is_empty()
        && k.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    if ok {
        Ok(k.to_string())
    } else {
        Err(format!("unsupported key `{k}` (bare keys only)"))
    }
}

fn header(h: &str) -> Result<String, String> {
    let h = h.trim();
    h.split('.')
        .map(|s| bare_key(s.trim()))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(h.split('.').map(str::trim).collect::<Vec<_>>().join("."))
}

fn value(s: &str) -> Result<Value, String> {
    match s.chars().next() {
        None => Err("missing value".into()),
        Some('"') => basic_string(s).map(Value::Str),
        Some('\'') => match s[1..].strip_suffix('\'') {
            Some(body) if !body.contains('\'') => Ok(Value::Str(body.to_string())),
            _ => Err("bad literal string".into()),
        },
        Some('[') => array(s),
        Some('{') => Err("inline tables are not supported".into()),
        _ => scalar(s),
    }
}

fn scalar(s: &str) -> Result<Value, String> {
    match s {
        "true" => return Ok(Value::Bool(true)),
        "false" => return Ok(Value::Bool(false)),
        _ => {}
    }
    if int_ok(s) {
        return s
            .replace('_', "")
            .parse()
            .map(Value::Int)
            .map_err(|_| format!("integer out of range `{s}`"));
    }
    if float_ok(s) {
        return s
            .replace('_', "")
            .parse()
            .map(Value::Float)
            .map_err(|_| format!("unsupported value `{s}`"));
    }
    Err(format!("unsupported value `{s}`"))
}

/// TOML digit run: digits with single underscores between digits.
fn digits(s: &str) -> bool {
    !s.is_empty()
        && !s.starts_with('_')
        && !s.ends_with('_')
        && !s.contains("__")
        && s.chars().all(|c| c.is_ascii_digit() || c == '_')
}

/// Decimal integer part: no leading zeros (`0` alone is fine).
fn int_part(s: &str) -> bool {
    digits(s) && (s == "0" || !s.starts_with('0'))
}

fn int_ok(s: &str) -> bool {
    int_part(s.strip_prefix(['+', '-']).unwrap_or(s))
}

fn float_ok(s: &str) -> bool {
    let s = s.strip_prefix(['+', '-']).unwrap_or(s);
    let (mant, exp) = match s.split_once(['e', 'E']) {
        Some((m, e)) => (m, Some(e)),
        None => (s, None),
    };
    let (whole, frac) = match mant.split_once('.') {
        Some((w, f)) => (w, Some(f)),
        None => (mant, None),
    };
    int_part(whole)
        && frac.map_or(true, digits)
        && exp.map_or(true, |e| digits(e.strip_prefix(['+', '-']).unwrap_or(e)))
        && (frac.is_some() || exp.is_some())
}

fn basic_string(s: &str) -> Result<String, String> {
    let (mut out, mut chars) = (String::new(), s[1..].chars());
    while let Some(c) = chars.next() {
        match c {
            '"' if chars.as_str().is_empty() => return Ok(out),
            '"' => return Err("text after string".into()),
            '\\' => out.push(match chars.next() {
                Some('n') => '\n',
                Some('t') => '\t',
                Some('r') => '\r',
                Some('"') => '"',
                Some('\\') => '\\',
                other => return Err(format!("unsupported escape `\\{}`", other.unwrap_or(' '))),
            }),
            c => out.push(c),
        }
    }
    Err("unterminated string".into())
}

fn array(s: &str) -> Result<Value, String> {
    let body = s[1..]
        .strip_suffix(']')
        .ok_or("unterminated or multi-line array")?;
    let (mut items, mut start, mut quote, mut escaped) = (Vec::new(), 0, None::<char>, false);
    for (i, c) in body.char_indices() {
        match quote {
            Some('"') if escaped => escaped = false,
            Some('"') if c == '\\' => escaped = true,
            Some(q) if c == q => quote = None,
            Some(_) => {}
            None if c == '"' || c == '\'' => quote = Some(c),
            None if c == '[' || c == '{' => {
                return Err("nested arrays and tables are not supported".into())
            }
            None if c == ',' => {
                items.push(&body[start..i]);
                start = i + 1;
            }
            None => {}
        }
    }
    items.push(&body[start..]);
    let last_blank = items.last().is_some_and(|t| t.trim().is_empty());
    if last_blank {
        items.pop();
    }
    items
        .iter()
        .map(|t| value(t.trim()))
        .collect::<Result<_, _>>()
        .map(Value::Array)
}

/// Typed access to one table, naming `section` in every error.
pub(crate) struct Fields<'a> {
    pub section: String,
    pub table: &'a Table,
}

impl Fields<'_> {
    fn invalid(&self, key: &'static str, want: &str) -> ConfigError {
        ConfigError::Invalid {
            section: self.section.clone(),
            key,
            msg: format!("expected {want}"),
        }
    }
    pub fn missing(&self, key: &'static str) -> ConfigError {
        ConfigError::Missing {
            section: self.section.clone(),
            key,
        }
    }
    pub fn bad(&self, key: &'static str, msg: String) -> ConfigError {
        ConfigError::Invalid {
            section: self.section.clone(),
            key,
            msg,
        }
    }
    pub fn get(&self, key: &str) -> Option<&Value> {
        self.table.get(key)
    }
    pub fn str(&self, key: &'static str) -> Result<Option<&str>, ConfigError> {
        match self.get(key) {
            None => Ok(None),
            Some(Value::Str(s)) => Ok(Some(s)),
            Some(_) => Err(self.invalid(key, "a string")),
        }
    }
    pub fn req_str(&self, key: &'static str) -> Result<&str, ConfigError> {
        let s = self.str(key)?.ok_or_else(|| self.missing(key))?;
        if s.trim().is_empty() {
            Err(self.bad(key, "must not be empty".into()))
        } else {
            Ok(s)
        }
    }
    pub fn bool(&self, key: &'static str, default: bool) -> Result<bool, ConfigError> {
        match self.get(key) {
            None => Ok(default),
            Some(Value::Bool(b)) => Ok(*b),
            Some(_) => Err(self.invalid(key, "true or false")),
        }
    }
    pub fn strings(&self, key: &'static str) -> Result<Vec<String>, ConfigError> {
        match self.get(key) {
            None => Ok(Vec::new()),
            Some(Value::Array(a)) => a
                .iter()
                .map(|v| match v {
                    Value::Str(s) => Ok(s.clone()),
                    _ => Err(self.invalid(key, "an array of strings")),
                })
                .collect(),
            Some(_) => Err(self.invalid(key, "an array of strings")),
        }
    }
}
