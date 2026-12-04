//! SCIM filters (RFC 7644 §3.4.2.2) and PATCH paths (§3.5.2): parsed into
//! a small tree and evaluated against a resource. `and` binds tighter than
//! `or`; nesting (parentheses, `not`, `[…]`) is capped at [`MAX_DEPTH`].
//! String comparisons ignore case (every attribute rws keeps has
//! `caseExact: false` except `id`, which is compared exactly).

use crate::service_discovery::json_lite::JsonValue;

pub const MAX_DEPTH: usize = 32;
/// Comparisons in one filter (a chain of `and`s is a tree that deep).
pub const MAX_TERMS: usize = 64;

/// `attr` or `attr.sub` (a schema URN prefix is dropped).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AttrPath {
    pub attr: String,
    pub sub: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Op {
    Eq,
    Ne,
    Co,
    Sw,
    Ew,
    Gt,
    Ge,
    Lt,
    Le,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Filter {
    And(Box<Filter>, Box<Filter>),
    Or(Box<Filter>, Box<Filter>),
    Not(Box<Filter>),
    Present(AttrPath),
    Compare(AttrPath, Op, JsonValue),
    /// `emails[type eq "work"]`: some element of `attr` matches.
    Value(String, Box<Filter>),
}

/// A PATCH `path`: `attr`, `attr.sub`, `attr[filter]` or `attr[filter].sub`.
#[derive(Debug, Clone, PartialEq)]
pub struct PatchPath {
    pub attr: String,
    pub filter: Option<Filter>,
    pub sub: Option<String>,
}

pub fn parse(text: &str) -> Result<Filter, String> {
    let mut p = Parser { s: text.as_bytes(), pos: 0, terms: 0 };
    let filter = p.or(0)?;
    p.space();
    if p.pos != p.s.len() {
        return Err(format!("unexpected text at position {} of the filter", p.pos));
    }
    Ok(filter)
}

pub fn parse_path(text: &str) -> Result<PatchPath, String> {
    let mut p = Parser { s: text.trim().as_bytes(), pos: 0, terms: 0 };
    let path = p.attr_path()?;
    let mut out = PatchPath { attr: path.attr, filter: None, sub: path.sub };
    if out.sub.is_none() && p.peek() == Some(b'[') {
        p.pos += 1;
        out.filter = Some(p.or(1)?);
        p.space();
        if p.peek() != Some(b']') {
            return Err("a path's [ has no ]".to_string());
        }
        p.pos += 1;
        if p.peek() == Some(b'.') {
            p.pos += 1;
            out.sub = Some(p.name()?);
        }
    }
    if p.pos != p.s.len() {
        return Err(format!("{text:?} is not an attribute path"));
    }
    Ok(out)
}

struct Parser<'a> {
    s: &'a [u8],
    pos: usize,
    terms: usize,
}

const URN_PREFIXES: [&str; 2] = ["urn:ietf:params:scim:schemas:core:2.0:user:", "urn:ietf:params:scim:schemas:core:2.0:group:"];

impl Parser<'_> {
    fn peek(&self) -> Option<u8> {
        self.s.get(self.pos).copied()
    }

    fn space(&mut self) {
        while self.peek() == Some(b' ') {
            self.pos += 1;
        }
    }

    /// A case-insensitive keyword followed by a space or `(`.
    fn keyword(&mut self, word: &str) -> bool {
        let end = self.pos + word.len();
        if self.s.get(self.pos..end).is_some_and(|w| w.eq_ignore_ascii_case(word.as_bytes())) && matches!(self.s.get(end), Some(b' ') | Some(b'(')) {
            self.pos = end;
            true
        } else {
            false
        }
    }

    fn or(&mut self, depth: usize) -> Result<Filter, String> {
        let mut left = self.and(depth)?;
        loop {
            self.space();
            if !self.keyword("or") {
                return Ok(left);
            }
            self.space();
            left = Filter::Or(Box::new(left), Box::new(self.and(depth)?));
        }
    }

    fn and(&mut self, depth: usize) -> Result<Filter, String> {
        let mut left = self.unary(depth)?;
        loop {
            let save = self.pos;
            self.space();
            if !self.keyword("and") {
                self.pos = save;
                return Ok(left);
            }
            self.space();
            left = Filter::And(Box::new(left), Box::new(self.unary(depth)?));
        }
    }

    fn unary(&mut self, depth: usize) -> Result<Filter, String> {
        if depth >= MAX_DEPTH {
            return Err(format!("the filter nests deeper than {MAX_DEPTH} levels"));
        }
        self.terms += 1;
        if self.terms > MAX_TERMS {
            return Err(format!("the filter has more than {MAX_TERMS} terms"));
        }
        self.space();
        if self.keyword("not") {
            self.space();
            if self.peek() != Some(b'(') {
                return Err("not must be followed by (".to_string());
            }
            return Ok(Filter::Not(Box::new(self.group(depth + 1)?)));
        }
        if self.peek() == Some(b'(') {
            return self.group(depth + 1);
        }
        let path = self.attr_path()?;
        if path.sub.is_none() && self.peek() == Some(b'[') {
            self.pos += 1;
            let inner = self.or(depth + 1)?;
            self.space();
            if self.peek() != Some(b']') {
                return Err("[ without ]".to_string());
            }
            self.pos += 1;
            return Ok(Filter::Value(path.attr, Box::new(inner)));
        }
        self.space();
        let start = self.pos;
        while self.peek().is_some_and(|b| b.is_ascii_alphabetic()) {
            self.pos += 1;
        }
        let op = String::from_utf8_lossy(&self.s[start..self.pos]).to_ascii_lowercase();
        if op == "pr" {
            return Ok(Filter::Present(path));
        }
        let op = match op.as_str() {
            "eq" => Op::Eq,
            "ne" => Op::Ne,
            "co" => Op::Co,
            "sw" => Op::Sw,
            "ew" => Op::Ew,
            "gt" => Op::Gt,
            "ge" => Op::Ge,
            "lt" => Op::Lt,
            "le" => Op::Le,
            other => return Err(format!("unknown filter operator {other:?}")),
        };
        self.space();
        Ok(Filter::Compare(path, op, self.value()?))
    }

    fn group(&mut self, depth: usize) -> Result<Filter, String> {
        self.pos += 1; // (
        let inner = self.or(depth)?;
        self.space();
        if self.peek() != Some(b')') {
            return Err("( without )".to_string());
        }
        self.pos += 1;
        Ok(inner)
    }

    fn name(&mut self) -> Result<String, String> {
        let start = self.pos;
        while self.peek().is_some_and(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-' || b == b'$') {
            self.pos += 1;
        }
        if start == self.pos {
            return Err(format!("expected an attribute name at position {start}"));
        }
        Ok(String::from_utf8_lossy(&self.s[start..self.pos]).into_owned())
    }

    fn attr_path(&mut self) -> Result<AttrPath, String> {
        self.space();
        let rest = String::from_utf8_lossy(&self.s[self.pos..]).to_ascii_lowercase();
        if let Some(prefix) = URN_PREFIXES.iter().find(|p| rest.starts_with(*p)) {
            self.pos += prefix.len();
        }
        let attr = self.name()?;
        let sub = if self.peek() == Some(b'.') {
            self.pos += 1;
            Some(self.name()?)
        } else {
            None
        };
        Ok(AttrPath { attr, sub })
    }

    fn value(&mut self) -> Result<JsonValue, String> {
        if self.peek() == Some(b'"') {
            let start = self.pos;
            self.pos += 1;
            while let Some(b) = self.peek() {
                self.pos += 1;
                match b {
                    b'\\' => self.pos += 1,
                    b'"' => {
                        let text = String::from_utf8_lossy(&self.s[start..self.pos]).into_owned();
                        return crate::service_discovery::json_lite::parse(&text);
                    }
                    _ => {}
                }
            }
            return Err("an unclosed string in the filter".to_string());
        }
        let start = self.pos;
        while self.peek().is_some_and(|b| !matches!(b, b' ' | b')' | b']')) {
            self.pos += 1;
        }
        let word = String::from_utf8_lossy(&self.s[start..self.pos]).into_owned();
        match word.as_str() {
            "true" => Ok(JsonValue::Bool(true)),
            "false" => Ok(JsonValue::Bool(false)),
            "null" => Ok(JsonValue::Null),
            _ => word.parse::<f64>().map(JsonValue::Number).map_err(|_| format!("{word:?} is not a filter value (strings need quotes)")),
        }
    }
}

/// `obj`'s attribute `name`, case-insensitively.
pub fn get<'a>(obj: &'a JsonValue, name: &str) -> Option<&'a JsonValue> {
    match obj {
        JsonValue::Object(pairs) => pairs.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v),
        _ => None,
    }
}

/// The values a path names in `obj`: one per array element for a
/// multi-valued attribute.
fn values<'a>(obj: &'a JsonValue, path: &AttrPath) -> Vec<&'a JsonValue> {
    let Some(top) = get(obj, &path.attr) else { return Vec::new() };
    let items: Vec<&JsonValue> = match top {
        JsonValue::Array(items) => items.iter().collect(),
        one => vec![one],
    };
    match &path.sub {
        None => items,
        Some(sub) => items.into_iter().filter_map(|item| get(item, sub)).collect(),
    }
}

fn compare(have: &JsonValue, op: Op, want: &JsonValue, exact: bool) -> bool {
    use std::cmp::Ordering;
    let order = match (have, want) {
        (JsonValue::String(a), JsonValue::String(b)) => {
            let (a, b) = if exact { (a.clone(), b.clone()) } else { (a.to_lowercase(), b.to_lowercase()) };
            return match op {
                Op::Eq => a == b,
                Op::Ne => a != b,
                Op::Co => a.contains(&b),
                Op::Sw => a.starts_with(&b),
                Op::Ew => a.ends_with(&b),
                Op::Gt => a > b,
                Op::Ge => a >= b,
                Op::Lt => a < b,
                Op::Le => a <= b,
            };
        }
        (JsonValue::Number(a), JsonValue::Number(b)) => a.partial_cmp(b),
        (JsonValue::Bool(a), JsonValue::Bool(b)) => Some(a.cmp(b)),
        (JsonValue::Null, JsonValue::Null) => Some(Ordering::Equal),
        _ => None,
    };
    match (op, order) {
        (Op::Eq, Some(o)) => o == Ordering::Equal,
        (Op::Ne, Some(o)) => o != Ordering::Equal,
        (Op::Ne, None) => true,
        (Op::Gt, Some(o)) => o == Ordering::Greater,
        (Op::Ge, Some(o)) => o != Ordering::Less,
        (Op::Lt, Some(o)) => o == Ordering::Less,
        (Op::Le, Some(o)) => o != Ordering::Greater,
        _ => false,
    }
}

fn present(value: &JsonValue) -> bool {
    match value {
        JsonValue::Null => false,
        JsonValue::String(s) => !s.is_empty(),
        JsonValue::Array(items) => !items.is_empty(),
        JsonValue::Object(pairs) => !pairs.is_empty(),
        _ => true,
    }
}

/// Whether `obj` matches. Depth is bounded by the parser.
pub fn matches(filter: &Filter, obj: &JsonValue) -> bool {
    match filter {
        Filter::And(a, b) => matches(a, obj) && matches(b, obj),
        Filter::Or(a, b) => matches(a, obj) || matches(b, obj),
        Filter::Not(f) => !matches(f, obj),
        Filter::Present(path) => values(obj, path).into_iter().any(present),
        Filter::Compare(path, op, want) => {
            let exact = path.sub.is_none() && path.attr.eq_ignore_ascii_case("id");
            let found = values(obj, path);
            if found.is_empty() {
                return *op == Op::Ne;
            }
            if *op == Op::Ne {
                return found.into_iter().all(|v| compare(v, Op::Ne, want, exact));
            }
            found.into_iter().any(|v| compare(v, *op, want, exact))
        }
        Filter::Value(attr, inner) => match get(obj, attr) {
            Some(JsonValue::Array(items)) => items.iter().any(|item| matches(inner, item)),
            Some(one) => matches(inner, one),
            None => false,
        },
    }
}
