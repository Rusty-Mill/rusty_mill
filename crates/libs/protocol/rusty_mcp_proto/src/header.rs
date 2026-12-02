//! Tool parameters mirrored into HTTP headers (2026-07-28, SEP-2243).
//!
//! A tool's `inputSchema` may mark a property with `x-mcp-header: "Name"`.
//! Over Streamable HTTP the client then sends that argument as
//! `Mcp-Param-Name`, and the server checks the header against the body, so a
//! proxy can route on it without parsing JSON. This module is the
//! transport-free part: reading the annotations, turning an argument into
//! header text, and comparing a received header with the body. Base64 is
//! left to the transports, which already carry it.

use core::fmt;
use rusty_json::Value;

/// The schema keyword that marks a mirrored property.
pub const ANNOTATION: &str = "x-mcp-header";
/// The header name is this prefix plus the annotation's value.
pub const PARAM_HEADER_PREFIX: &str = "Mcp-Param-";
/// Opens a Base64-wrapped header value (`Mcp-Name`, `Mcp-Param-*`).
pub const BASE64_PREFIX: &str = "=?base64?";
/// Closes a Base64-wrapped header value.
pub const BASE64_SUFFIX: &str = "?=";

/// Largest integer a mirrored parameter may carry (2^53 - 1).
const MAX_SAFE_INTEGER: i64 = (1 << 53) - 1;

/// One `x-mcp-header` annotation of a tool.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderParam {
    /// The annotation's value: the `{Name}` of `Mcp-Param-{Name}`.
    pub name: String,
    /// The chain of `properties` keys from the schema root to the property.
    pub path: Vec<String>,
}

/// Why a tool's `x-mcp-header` annotations are invalid. A client drops such
/// a tool from `tools/list`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HeaderParamError(String);

impl fmt::Display for HeaderParamError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for HeaderParamError {}

impl HeaderParam {
    /// The full header name, `Mcp-Param-{Name}`.
    pub fn header_name(&self) -> String {
        format!("{PARAM_HEADER_PREFIX}{}", self.name)
    }

    /// The argument this parameter mirrors, as header text before any
    /// Base64 wrapping. `None` when it is absent or `null`: the header is then
    /// omitted, and a server must not expect it.
    pub fn value_in(&self, arguments: Option<&Value>) -> Option<String> {
        header_text(self.argument(arguments)?)
    }

    /// The argument at this parameter's path, unless absent or `null`.
    pub fn argument<'a>(&self, arguments: Option<&'a Value>) -> Option<&'a Value> {
        let mut v = arguments?;
        for key in &self.path {
            v = v.get(key)?;
        }
        (!v.is_null()).then_some(v)
    }

    /// Whether the decoded header value `header` carries `body`. Numbers
    /// compare numerically (`42` equals `42.0`), the rest as text.
    pub fn matches(&self, header: &str, body: &Value) -> bool {
        match body.as_f64() {
            Some(n) => header.parse::<f64>().is_ok_and(|h| h == n),
            None => header_text(body).is_some_and(|b| b == header),
        }
    }
}

/// An argument as header text: strings as they are, integers in decimal,
/// booleans as `true`/`false`. `None` for anything else.
fn header_text(v: &Value) -> Option<String> {
    if let Some(s) = v.as_str() {
        return Some(s.to_owned());
    }
    if let Some(b) = v.as_bool() {
        return Some(b.to_string());
    }
    let f = v.as_f64()?;
    let whole = f.fract() == 0.0 && f.abs() <= MAX_SAFE_INTEGER as f64;
    // Truncation is exact: `f` is whole and within ±2^53.
    #[allow(clippy::cast_possible_truncation)]
    whole.then(|| (f as i64).to_string())
}

/// Every `x-mcp-header` annotation in `input_schema`, checked against the
/// spec's constraints: a non-empty HTTP token, unique ignoring case, on a
/// `string`/`integer`/`boolean` property reached from the root through
/// `properties` keys alone.
///
/// # Errors
/// The first constraint an annotation breaks.
pub fn header_params(input_schema: &Value) -> Result<Vec<HeaderParam>, HeaderParamError> {
    let mut out = Vec::new();
    collect(input_schema, &mut Vec::new(), true, &mut out)?;
    for (i, p) in out.iter().enumerate() {
        if out[..i]
            .iter()
            .any(|q| q.name.eq_ignore_ascii_case(&p.name))
        {
            return Err(HeaderParamError(format!(
                "{ANNOTATION} `{}` is used twice",
                p.name
            )));
        }
    }
    Ok(out)
}

/// Keywords whose value is a schema, or an array of schemas. Every other
/// keyword (`enum`, `default`, `dependentRequired`, unknown ones) holds data
/// and is never searched.
const SUBSCHEMAS: [&str; 15] = [
    "additionalItems",
    "additionalProperties",
    "allOf",
    "anyOf",
    "contains",
    "else",
    "if",
    "items",
    "not",
    "oneOf",
    "prefixItems",
    "propertyNames",
    "then",
    "unevaluatedItems",
    "unevaluatedProperties",
];

/// Keywords whose value maps names to schemas.
const SCHEMA_MAPS: [&str; 6] = [
    "properties",
    "dependencies",
    "patternProperties",
    "$defs",
    "definitions",
    "dependentSchemas",
];

/// Walk the schema (or array of schemas) `node`. `reachable` stays true only
/// along a chain of `properties`.
fn collect(
    node: &Value,
    path: &mut Vec<String>,
    reachable: bool,
    out: &mut Vec<HeaderParam>,
) -> Result<(), HeaderParamError> {
    if let Some(items) = node.as_array() {
        for item in items {
            collect(item, path, false, out)?;
        }
        return Ok(());
    }
    let Some(obj) = node.as_object() else {
        return Ok(());
    };
    if let Some(raw) = obj.get(ANNOTATION) {
        if !reachable || path.is_empty() {
            return Err(HeaderParamError(format!(
                "{ANNOTATION} at `{}` is not reachable through `properties` alone",
                path.join(".")
            )));
        }
        out.push(annotated(raw, node, path)?);
    }
    for (key, child) in obj.iter() {
        let key = key.as_str();
        if SUBSCHEMAS.contains(&key) {
            collect(child, path, false, out)?;
            continue;
        }
        let Some(map) = child.as_object().filter(|_| SCHEMA_MAPS.contains(&key)) else {
            continue;
        };
        // A map's keys are names, not keywords: walk each value as a schema.
        // Only `properties` keeps the chain reachable.
        let keep = reachable && key == "properties";
        for (name, sub) in map.iter() {
            path.push(name.clone());
            collect(sub, path, keep, out)?;
            path.pop();
        }
    }
    Ok(())
}

/// The annotation `raw` on the property `schema` at `path`.
fn annotated(
    raw: &Value,
    schema: &Value,
    path: &[String],
) -> Result<HeaderParam, HeaderParamError> {
    let at = path.join(".");
    let name = raw
        .as_str()
        .filter(|n| !n.is_empty() && n.bytes().all(is_tchar))
        .ok_or_else(|| HeaderParamError(format!("{ANNOTATION} at `{at}` is not an HTTP token")))?;
    let primitive = matches!(
        schema.get("type").and_then(Value::as_str),
        Some("string" | "integer" | "boolean")
    );
    if !primitive {
        return Err(HeaderParamError(format!(
            "{ANNOTATION} at `{at}` is on a property that is not string, integer or boolean"
        )));
    }
    Ok(HeaderParam {
        name: name.to_owned(),
        path: path.to_vec(),
    })
}

/// RFC 9110 `tchar`.
fn is_tchar(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b"!#$%&'*+-.^_`|~".contains(&b)
}

/// Whether `value` may go in a header as it is. Otherwise it must be sent
/// Base64-wrapped: empty, non-ASCII or control characters, surrounding
/// whitespace, or text that looks like the wrapper itself.
pub fn is_plain_header_value(value: &str) -> bool {
    !value.is_empty()
        && value.trim() == value
        && value.bytes().all(|b| (0x20..=0x7e).contains(&b))
        && base64_payload(value).is_none()
}

/// The Base64 text inside a `=?base64?...?=` value, or `None` when `raw` is
/// not wrapped.
pub fn base64_payload(raw: &str) -> Option<&str> {
    raw.strip_prefix(BASE64_PREFIX)?.strip_suffix(BASE64_SUFFIX)
}
