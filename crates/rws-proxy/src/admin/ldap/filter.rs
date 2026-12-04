//! LDAP search filters (RFC 4515) to BER (RFC 4511 §4.5.1.7): `&`, `|`,
//! `!`, `=` (equality, presence, substrings), `>=`, `<=`, `~=`. Nesting is
//! capped at [`MAX_DEPTH`]; values take `\XX` escapes, and [`escape`]
//! makes user input safe to put in one.

use super::ber;

/// Filters nest no deeper than this.
pub const MAX_DEPTH: usize = 32;

/// `value` with RFC 4515's special characters (`*`, `(`, `)`, `\`, NUL)
/// escaped, so `(uid={username})` can't be turned into another filter.
pub fn escape(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for c in value.chars() {
        match c {
            '*' | '(' | ')' | '\\' | '\0' => out.push_str(&format!("\\{:02x}", c as u32)),
            _ => out.push(c),
        }
    }
    out
}

/// `template` with each `{name}` replaced by its escaped value.
/// One pass, so a value that itself reads `{dn}` stays text.
pub fn fill(template: &str, values: &[(&str, &str)]) -> String {
    let mut out = String::with_capacity(template.len());
    let mut rest = template;
    while let Some(open) = rest.find('{') {
        out.push_str(&rest[..open]);
        let after = &rest[open + 1..];
        match after.find('}').and_then(|close| values.iter().find(|(name, _)| *name == &after[..close]).map(|(_, v)| (close, v))) {
            Some((close, value)) => {
                out.push_str(&escape(value));
                rest = &after[close + 1..];
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out.push_str(rest);
    out
}

/// The BER encoding of `filter`.
pub fn encode(filter: &str) -> Result<Vec<u8>, String> {
    let filter = filter.trim();
    let mut pos = 0;
    let encoded = parse(filter.as_bytes(), &mut pos, 0)?;
    if pos != filter.len() {
        return Err(format!("LDAP filter {filter:?}: unexpected text after position {pos}"));
    }
    Ok(encoded)
}

fn parse(s: &[u8], pos: &mut usize, depth: usize) -> Result<Vec<u8>, String> {
    if depth >= MAX_DEPTH {
        return Err(format!("LDAP filter nested deeper than {MAX_DEPTH} levels"));
    }
    if s.get(*pos) != Some(&b'(') {
        return Err(format!("LDAP filter: expected '(' at position {pos}"));
    }
    *pos += 1;
    let encoded = match s.get(*pos) {
        Some(b'&') | Some(b'|') => {
            let tag = if s[*pos] == b'&' { 0xa0 } else { 0xa1 };
            *pos += 1;
            let mut parts = Vec::new();
            while s.get(*pos) == Some(&b'(') {
                parts.push(parse(s, pos, depth + 1)?);
            }
            if parts.is_empty() {
                return Err("LDAP filter: an empty & or |".to_string());
            }
            ber::constructed(tag, &parts)
        }
        Some(b'!') => {
            *pos += 1;
            ber::tlv(0xa2, &parse(s, pos, depth + 1)?)
        }
        _ => item(s, pos)?,
    };
    if s.get(*pos) != Some(&b')') {
        return Err(format!("LDAP filter: expected ')' at position {pos}"));
    }
    *pos += 1;
    Ok(encoded)
}

/// `attr op value` up to the closing parenthesis.
fn item(s: &[u8], pos: &mut usize) -> Result<Vec<u8>, String> {
    let start = *pos;
    while *pos < s.len() && !matches!(s[*pos], b'=' | b'>' | b'<' | b'~' | b'(' | b')') {
        *pos += 1;
    }
    let attr = std::str::from_utf8(&s[start..*pos]).map_err(|_| "LDAP filter: an attribute name isn't UTF-8")?.trim();
    if attr.is_empty() || !attr.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b';' || b == b'.') {
        return Err(format!("LDAP filter: {attr:?} isn't an attribute name"));
    }
    let op = match (s.get(*pos), s.get(*pos + 1)) {
        (Some(b'='), _) => {
            *pos += 1;
            b'='
        }
        (Some(&c @ (b'>' | b'<' | b'~')), Some(b'=')) => {
            *pos += 2;
            c
        }
        _ => return Err(format!("LDAP filter: expected an operator after {attr:?}")),
    };
    let value_start = *pos;
    while *pos < s.len() && s[*pos] != b')' {
        if s[*pos] == b'(' {
            return Err("LDAP filter: '(' in a value must be escaped as \\28".to_string());
        }
        *pos += 1;
    }
    let raw = &s[value_start..*pos];
    let attr_tlv = ber::octets(ber::OCTET_STRING, attr.as_bytes());
    let pair = |tag: u8, value: Vec<u8>| ber::tlv(tag, &[attr_tlv.clone(), ber::octets(ber::OCTET_STRING, &value)].concat());
    Ok(match op {
        b'>' => pair(0xa5, unescape(raw)?),
        b'<' => pair(0xa6, unescape(raw)?),
        b'~' => pair(0xa8, unescape(raw)?),
        _ if raw == b"*" => ber::octets(0x87, attr.as_bytes()),
        _ if raw.contains(&b'*') => {
            let pieces: Vec<&[u8]> = raw.split(|b| *b == b'*').collect();
            let last = pieces.len() - 1;
            let mut subs = Vec::new();
            for (i, piece) in pieces.iter().enumerate() {
                if piece.is_empty() {
                    continue;
                }
                let tag = if i == 0 { 0x80 } else if i == last { 0x82 } else { 0x81 };
                subs.push(ber::octets(tag, &unescape(piece)?));
            }
            ber::tlv(0xa4, &[attr_tlv, ber::constructed(ber::SEQUENCE, &subs)].concat())
        }
        _ => pair(0xa3, unescape(raw)?),
    })
}

/// A filter value with its `\XX` escapes decoded.
fn unescape(raw: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::with_capacity(raw.len());
    let mut i = 0;
    while i < raw.len() {
        if raw[i] == b'\\' {
            let hex = raw.get(i + 1..i + 3).and_then(|h| std::str::from_utf8(h).ok()).and_then(|h| u8::from_str_radix(h, 16).ok());
            out.push(hex.ok_or("LDAP filter: '\\' must start a two-digit hex escape")?);
            i += 3;
        } else {
            out.push(raw[i]);
            i += 1;
        }
    }
    Ok(out)
}
