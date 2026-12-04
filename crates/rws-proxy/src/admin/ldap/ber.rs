//! The BER subset LDAP uses (RFC 4511 §5.1, X.690): definite lengths,
//! single-byte tags. Decoding walks TLVs with a cursor and never recurses,
//! so a hostile server can't exhaust the stack.

/// Universal and LDAP tags used here.
pub const BOOLEAN: u8 = 0x01;
pub const INTEGER: u8 = 0x02;
pub const OCTET_STRING: u8 = 0x04;
pub const ENUMERATED: u8 = 0x0a;
pub const SEQUENCE: u8 = 0x30;
pub const SET: u8 = 0x31;

/// One encoded element: `tag`, length, `content`.
pub fn tlv(tag: u8, content: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(content.len() + 6);
    out.push(tag);
    push_length(&mut out, content.len());
    out.extend_from_slice(content);
    out
}

fn push_length(out: &mut Vec<u8>, len: usize) {
    if len < 0x80 {
        out.push(len as u8);
    } else {
        let bytes = (len as u64).to_be_bytes();
        let skip = bytes.iter().take_while(|b| **b == 0).count();
        out.push(0x80 | (8 - skip) as u8);
        out.extend_from_slice(&bytes[skip..]);
    }
}

/// A non-negative INTEGER (or ENUMERATED, with `tag`).
pub fn integer(tag: u8, value: u64) -> Vec<u8> {
    let bytes = value.to_be_bytes();
    let mut skip = bytes.iter().take_while(|b| **b == 0).count().min(7);
    // A leading bit set would read as negative.
    if bytes[skip] & 0x80 != 0 {
        skip -= 1;
    }
    tlv(tag, &bytes[skip..])
}

pub fn octets(tag: u8, value: &[u8]) -> Vec<u8> {
    tlv(tag, value)
}

/// Elements concatenated inside a constructed `tag`.
pub fn constructed(tag: u8, parts: &[Vec<u8>]) -> Vec<u8> {
    tlv(tag, &parts.concat())
}

/// Reads elements one after another from a buffer.
#[derive(Debug, Clone, Copy)]
pub struct Reader<'a> {
    rest: &'a [u8],
}

impl<'a> Reader<'a> {
    pub fn new(bytes: &'a [u8]) -> Reader<'a> {
        Reader { rest: bytes }
    }

    pub fn is_empty(&self) -> bool {
        self.rest.is_empty()
    }

    /// The tag of the next element, without reading it.
    pub fn peek_tag(&self) -> Option<u8> {
        self.rest.first().copied()
    }

    /// The next element: its tag and content.
    pub fn next(&mut self) -> Result<(u8, &'a [u8]), String> {
        let (tag, header, len) = head(self.rest)?.ok_or("truncated BER element")?;
        if self.rest.len() - header < len {
            return Err("truncated BER element".to_string());
        }
        let content = &self.rest[header..header + len];
        self.rest = &self.rest[header + len..];
        Ok((tag, content))
    }

    /// The next element, which must have `tag`.
    pub fn expect(&mut self, tag: u8) -> Result<&'a [u8], String> {
        match self.next()? {
            (t, content) if t == tag => Ok(content),
            (t, _) => Err(format!("expected BER tag {tag:#04x}, got {t:#04x}")),
        }
    }

    /// The next element as an unsigned integer (INTEGER or ENUMERATED).
    pub fn integer(&mut self, tag: u8) -> Result<u64, String> {
        let content = self.expect(tag)?;
        if content.is_empty() || content.len() > 9 || (content.len() == 9 && content[0] != 0) || content[0] & 0x80 != 0 {
            return Err("an LDAP integer out of range".to_string());
        }
        Ok(content.iter().fold(0u64, |n, b| (n << 8) | u64::from(*b)))
    }
}

/// The tag, header length and content length of the element at the start
/// of `bytes`; `Ok(None)` when the header itself isn't complete yet.
pub fn head(bytes: &[u8]) -> Result<Option<(u8, usize, usize)>, String> {
    let Some(&tag) = bytes.first() else { return Ok(None) };
    if tag & 0x1f == 0x1f {
        return Err("multi-byte BER tags aren't used by LDAP".to_string());
    }
    let Some(&first) = bytes.get(1) else { return Ok(None) };
    if first < 0x80 {
        return Ok(Some((tag, 2, first as usize)));
    }
    let n = (first & 0x7f) as usize;
    if n == 0 {
        return Err("indefinite BER lengths aren't allowed in LDAP".to_string());
    }
    if n > 4 {
        return Err("a BER length over 4 GiB".to_string());
    }
    let Some(len_bytes) = bytes.get(2..2 + n) else { return Ok(None) };
    let len = len_bytes.iter().fold(0usize, |n, b| (n << 8) | *b as usize);
    Ok(Some((tag, 2 + n, len)))
}
