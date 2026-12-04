//! Admin sign-in against LDAP or Active Directory (18.41.0, #105).
//!
//! ```toml
//! [admin]
//! ldap_url               = "ldaps://ldap.example.com"         # ldap:// or ldaps://; several, space-separated, tried in turn
//! ldap_ca_file           = "/etc/rws/ldap-ca.pem"             # a private CA (else the WebPKI roots)
//! ldap_bind_dn           = "cn=rws,ou=services,dc=example,dc=com"   # to search; empty: anonymous
//! ldap_bind_password_env = "RWS_LDAP_PASSWORD"
//! ldap_user_base         = "ou=people,dc=example,dc=com"
//! ldap_user_filter       = "(uid={username})"                 # AD: "(sAMAccountName={username})"
//! ldap_group_attribute   = "memberOf"                         # groups on the user's entry
//! ldap_group_base        = ""                                 # or search groups: "ou=groups,dc=example,dc=com"
//! ldap_group_filter      = "(|(member={dn})(uniqueMember={dn}))"
//! ldap_roles             = ["rws-admins=admin", "shop-team=operator@shop.example.com"]
//! ```
//!
//! A sign-in searches `ldap_user_base` for exactly one entry matching
//! `ldap_user_filter` (the username escaped per RFC 4515), reads its groups
//! — the `ldap_group_attribute` values, and with `ldap_group_base` the
//! groups whose `ldap_group_filter` matches the user's DN — and then binds
//! as the user with the password, which is what checks it. An empty
//! password is refused before anything is sent (an LDAP bind with a DN and
//! no password is an unauthenticated bind that succeeds). Groups match
//! `ldap_roles` by their common name (`cn=rws-admins,…` → `rws-admins`) or
//! their whole DN, case-insensitively.
//!
//! The client is rws's own (BER in [`ber`], filters in [`filter`]): simple
//! binds and subtree searches, over TCP or TLS, every read and write bounded
//! by [`TIMEOUT`].

pub mod ber;
pub mod filter;

use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

use super::scope::{self, Grant, Grants};

/// Connect, read and write timeout for each LDAP operation.
pub const TIMEOUT: Duration = Duration::from_secs(5);
/// The largest LDAP message read (a user entry with its groups fits easily).
pub const MAX_MESSAGE: usize = 4 * 1024 * 1024;

pub const RWS_CONFIG_ADMIN_LDAP_URL: &str = "RWS_CONFIG_ADMIN_LDAP_URL";
pub const RWS_CONFIG_ADMIN_LDAP_CA_FILE: &str = "RWS_CONFIG_ADMIN_LDAP_CA_FILE";
pub const RWS_CONFIG_ADMIN_LDAP_BIND_DN: &str = "RWS_CONFIG_ADMIN_LDAP_BIND_DN";
pub const RWS_CONFIG_ADMIN_LDAP_BIND_PASSWORD_ENV: &str = "RWS_CONFIG_ADMIN_LDAP_BIND_PASSWORD_ENV";
pub const RWS_CONFIG_ADMIN_LDAP_USER_BASE: &str = "RWS_CONFIG_ADMIN_LDAP_USER_BASE";
pub const RWS_CONFIG_ADMIN_LDAP_USER_FILTER: &str = "RWS_CONFIG_ADMIN_LDAP_USER_FILTER";
pub const RWS_CONFIG_ADMIN_LDAP_GROUP_ATTRIBUTE: &str = "RWS_CONFIG_ADMIN_LDAP_GROUP_ATTRIBUTE";
pub const RWS_CONFIG_ADMIN_LDAP_GROUP_BASE: &str = "RWS_CONFIG_ADMIN_LDAP_GROUP_BASE";
pub const RWS_CONFIG_ADMIN_LDAP_GROUP_FILTER: &str = "RWS_CONFIG_ADMIN_LDAP_GROUP_FILTER";
pub const RWS_CONFIG_ADMIN_LDAP_ROLES: &str = "RWS_CONFIG_ADMIN_LDAP_ROLES";

pub const DEFAULT_USER_FILTER: &str = "(uid={username})";
pub const DEFAULT_GROUP_ATTRIBUTE: &str = "memberOf";
pub const DEFAULT_GROUP_FILTER: &str = "(|(member={dn})(uniqueMember={dn}))";

/// `[admin] ldap_*`.
#[derive(Clone, PartialEq)]
pub struct LdapConfig {
    /// Servers in the order tried.
    pub urls: Vec<String>,
    pub ca_file: String,
    pub bind_dn: String,
    pub bind_password: String,
    pub user_base: String,
    pub user_filter: String,
    pub group_attribute: String,
    pub group_base: String,
    pub group_filter: String,
    pub roles: Vec<(String, Grant)>,
}

impl std::fmt::Debug for LdapConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LdapConfig")
            .field("urls", &self.urls)
            .field("bind_dn", &self.bind_dn)
            .field("bind_password", &if self.bind_password.is_empty() { "" } else { "(hidden)" })
            .field("user_base", &self.user_base)
            .field("user_filter", &self.user_filter)
            .field("group_attribute", &self.group_attribute)
            .field("group_base", &self.group_base)
            .field("group_filter", &self.group_filter)
            .field("roles", &self.roles)
            .finish()
    }
}

impl LdapConfig {
    /// From `get` (the environment, or a config being checked); `Ok(None)`
    /// when `ldap_url` is unset. `env` reads the bind password's variable.
    pub fn from(get: &dyn Fn(&str) -> Option<String>, env: &dyn Fn(&str) -> Option<String>) -> Result<Option<LdapConfig>, String> {
        let read = |key: &str| get(key).unwrap_or_default().trim().to_string();
        let urls: Vec<String> = read(RWS_CONFIG_ADMIN_LDAP_URL).split([' ', ',']).map(str::trim).filter(|u| !u.is_empty()).map(str::to_string).collect();
        if urls.is_empty() {
            return Ok(None);
        }
        for url in &urls {
            Server::parse(url)?;
        }
        let bind_dn = read(RWS_CONFIG_ADMIN_LDAP_BIND_DN);
        let password_env = read(RWS_CONFIG_ADMIN_LDAP_BIND_PASSWORD_ENV);
        let bind_password = match (bind_dn.is_empty(), password_env.is_empty()) {
            (true, _) => String::new(),
            (false, true) => return Err("[admin] ldap_bind_dn needs ldap_bind_password_env (the variable holding its password)".to_string()),
            (false, false) => env(&password_env).filter(|p| !p.is_empty()).ok_or_else(|| format!("[admin] ldap_bind_password_env: {password_env} is unset or empty"))?,
        };
        let user_base = read(RWS_CONFIG_ADMIN_LDAP_USER_BASE);
        if user_base.is_empty() {
            return Err("[admin] ldap_url needs ldap_user_base (where to search for users, e.g. \"ou=people,dc=example,dc=com\")".to_string());
        }
        let or = |value: String, default: &str| if value.is_empty() { default.to_string() } else { value };
        let user_filter = or(read(RWS_CONFIG_ADMIN_LDAP_USER_FILTER), DEFAULT_USER_FILTER);
        if !user_filter.contains("{username}") {
            return Err(format!("[admin] ldap_user_filter = {user_filter:?} has no {{username}}"));
        }
        filter::encode(&filter::fill(&user_filter, &[("username", "x")])).map_err(|e| format!("[admin] ldap_user_filter: {e}"))?;
        let group_filter = or(read(RWS_CONFIG_ADMIN_LDAP_GROUP_FILTER), DEFAULT_GROUP_FILTER);
        filter::encode(&filter::fill(&group_filter, &[("dn", "x"), ("username", "x")])).map_err(|e| format!("[admin] ldap_group_filter: {e}"))?;
        let roles = scope::parse_grant_map(&read(RWS_CONFIG_ADMIN_LDAP_ROLES), "[admin] ldap_roles")?;
        if roles.is_empty() {
            return Err("[admin] ldap_url needs ldap_roles (e.g. [\"rws-admins=admin\"]): nobody signing in would get a role".to_string());
        }
        Ok(Some(LdapConfig {
            urls,
            ca_file: read(RWS_CONFIG_ADMIN_LDAP_CA_FILE),
            bind_dn,
            bind_password,
            user_base,
            user_filter,
            group_attribute: or(read(RWS_CONFIG_ADMIN_LDAP_GROUP_ATTRIBUTE), DEFAULT_GROUP_ATTRIBUTE),
            group_base: read(RWS_CONFIG_ADMIN_LDAP_GROUP_BASE),
            group_filter,
            roles,
        }))
    }
}

/// Who signed in.
#[derive(Debug, Clone, PartialEq)]
pub struct LdapUser {
    pub dn: String,
    pub username: String,
    pub email: Option<String>,
    /// Group DNs and their common names.
    pub groups: Vec<String>,
}

impl LdapUser {
    /// Their grants under `roles`.
    pub fn grants(&self, roles: &[(String, Grant)]) -> Grants {
        scope::grants_for(roles, self.email.as_deref(), &self.groups)
    }
}

/// Why a sign-in failed.
#[derive(Debug, Clone, PartialEq)]
pub enum Failure {
    /// Unknown user, wrong password, or several entries matched.
    Credentials,
    /// No server answered properly; the reason, for the log.
    Unavailable(String),
}

/// Check `username` and `password` against the directory.
pub fn authenticate(config: &LdapConfig, username: &str, password: &str) -> Result<LdapUser, Failure> {
    let username = username.trim();
    if password.is_empty() || username.is_empty() || username.len() > 256 || username.chars().any(char::is_control) {
        return Err(Failure::Credentials);
    }
    let mut last = String::new();
    for url in &config.urls {
        match Connection::open(url, &config.ca_file) {
            Ok(mut conn) => {
                let result = conn.sign_in(config, username, password);
                conn.unbind();
                return result;
            }
            Err(e) => last = format!("{url}: {e}"),
        }
    }
    Err(Failure::Unavailable(last))
}

/// `scheme://host[:port]`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub tls: bool,
    pub host: String,
    pub port: u16,
}

impl Server {
    pub fn parse(url: &str) -> Result<Server, String> {
        let (tls, rest) = if let Some(rest) = url.strip_prefix("ldaps://") {
            (true, rest)
        } else if let Some(rest) = url.strip_prefix("ldap://") {
            (false, rest)
        } else {
            return Err(format!("[admin] ldap_url = {url:?}: expected ldap://host[:port] or ldaps://host[:port]"));
        };
        let rest = rest.trim_end_matches('/');
        let (host, port) = if let Some(v6) = rest.strip_prefix('[') {
            let (host, after) = v6.split_once(']').ok_or_else(|| format!("[admin] ldap_url = {url:?}: unclosed ["))?;
            (host.to_string(), after.strip_prefix(':'))
        } else {
            match rest.rsplit_once(':') {
                Some((host, port)) => (host.to_string(), Some(port)),
                None => (rest.to_string(), None),
            }
        };
        let port = match port {
            Some(p) => p.parse::<u16>().ok().filter(|p| *p != 0).ok_or_else(|| format!("[admin] ldap_url = {url:?}: bad port"))?,
            None if tls => 636,
            None => 389,
        };
        if host.is_empty() || host.contains('/') {
            return Err(format!("[admin] ldap_url = {url:?}: no host"));
        }
        #[cfg(not(feature = "http2"))]
        if tls {
            return Err(format!("[admin] ldap_url = {url:?}: ldaps:// needs a build with TLS (the http2 feature)"));
        }
        Ok(Server { tls, host, port })
    }
}

enum Stream {
    Plain(TcpStream),
    #[cfg(feature = "http2")]
    Tls(Box<rustls::StreamOwned<rustls::ClientConnection, TcpStream>>),
}

impl Read for Stream {
    fn read(&mut self, buf: &mut [u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(s) => s.read(buf),
            #[cfg(feature = "http2")]
            Stream::Tls(s) => s.read(buf),
        }
    }
}

impl Write for Stream {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        match self {
            Stream::Plain(s) => s.write(buf),
            #[cfg(feature = "http2")]
            Stream::Tls(s) => s.write(buf),
        }
    }

    fn flush(&mut self) -> std::io::Result<()> {
        match self {
            Stream::Plain(s) => s.flush(),
            #[cfg(feature = "http2")]
            Stream::Tls(s) => s.flush(),
        }
    }
}

struct Connection {
    stream: Stream,
    next_id: u64,
    buffer: Vec<u8>,
}

/// A decoded LDAP response.
#[derive(Debug, Clone, PartialEq)]
#[doc(hidden)]
pub enum Message {
    BindResponse { id: u64, code: u64, diagnostic: String },
    SearchEntry { id: u64, dn: String, attributes: Vec<(String, Vec<Vec<u8>>)> },
    SearchDone { id: u64, code: u64, diagnostic: String },
    /// A referral to another server (not followed).
    SearchReference { id: u64 },
    /// An unsolicited notification, e.g. notice of disconnection (id 0).
    Extended { id: u64, code: u64, diagnostic: String },
    Other { id: u64, tag: u8 },
}

/// Result codes (RFC 4511 §4.1.9) that matter here.
const SUCCESS: u64 = 0;
const SIZE_LIMIT_EXCEEDED: u64 = 4;
const INVALID_CREDENTIALS: u64 = 49;

/// Decode one LDAPMessage (the whole TLV).
#[doc(hidden)]
pub fn decode_message(bytes: &[u8]) -> Result<Message, String> {
    let mut outer = ber::Reader::new(bytes);
    let message = outer.expect(ber::SEQUENCE)?;
    let mut fields = ber::Reader::new(message);
    let id = fields.integer(ber::INTEGER)?;
    let (tag, op) = fields.next()?;
    let result = |op: &[u8]| -> Result<(u64, String), String> {
        let mut r = ber::Reader::new(op);
        let code = r.integer(ber::ENUMERATED)?;
        r.expect(ber::OCTET_STRING)?;
        let diagnostic = String::from_utf8_lossy(r.expect(ber::OCTET_STRING)?).into_owned();
        Ok((code, diagnostic))
    };
    Ok(match tag {
        0x61 => {
            let (code, diagnostic) = result(op)?;
            Message::BindResponse { id, code, diagnostic }
        }
        0x64 => {
            let mut r = ber::Reader::new(op);
            let dn = String::from_utf8_lossy(r.expect(ber::OCTET_STRING)?).into_owned();
            let mut list = ber::Reader::new(r.expect(ber::SEQUENCE)?);
            let mut attributes = Vec::new();
            while !list.is_empty() {
                let mut attr = ber::Reader::new(list.expect(ber::SEQUENCE)?);
                let name = String::from_utf8_lossy(attr.expect(ber::OCTET_STRING)?).into_owned();
                let mut values = ber::Reader::new(attr.expect(ber::SET)?);
                let mut vals = Vec::new();
                while !values.is_empty() {
                    vals.push(values.expect(ber::OCTET_STRING)?.to_vec());
                }
                attributes.push((name, vals));
            }
            Message::SearchEntry { id, dn, attributes }
        }
        0x65 => {
            let (code, diagnostic) = result(op)?;
            Message::SearchDone { id, code, diagnostic }
        }
        0x73 => Message::SearchReference { id },
        0x78 => {
            let (code, diagnostic) = result(op)?;
            Message::Extended { id, code, diagnostic }
        }
        tag => Message::Other { id, tag },
    })
}

/// A BindRequest for `dn` with a simple password.
#[doc(hidden)]
pub fn bind_request(id: u64, dn: &str, password: &str) -> Vec<u8> {
    let bind = ber::constructed(0x60, &[ber::integer(ber::INTEGER, 3), ber::octets(ber::OCTET_STRING, dn.as_bytes()), ber::octets(0x80, password.as_bytes())]);
    ber::constructed(ber::SEQUENCE, &[ber::integer(ber::INTEGER, id), bind])
}

/// A subtree SearchRequest.
#[doc(hidden)]
pub fn search_request(id: u64, base: &str, filter: &[u8], attributes: &[&str], size_limit: u64) -> Vec<u8> {
    let attrs: Vec<Vec<u8>> = attributes.iter().map(|a| ber::octets(ber::OCTET_STRING, a.as_bytes())).collect();
    let search = ber::constructed(
        0x63,
        &[
            ber::octets(ber::OCTET_STRING, base.as_bytes()),
            ber::integer(ber::ENUMERATED, 2), // wholeSubtree
            ber::integer(ber::ENUMERATED, 0), // neverDerefAliases
            ber::integer(ber::INTEGER, size_limit),
            ber::integer(ber::INTEGER, TIMEOUT.as_secs()),
            ber::tlv(ber::BOOLEAN, &[0]),
            filter.to_vec(),
            ber::constructed(ber::SEQUENCE, &attrs),
        ],
    );
    ber::constructed(ber::SEQUENCE, &[ber::integer(ber::INTEGER, id), search])
}

impl Connection {
    fn open(url: &str, ca_file: &str) -> Result<Connection, String> {
        let server = Server::parse(url)?;
        let addresses = std::net::ToSocketAddrs::to_socket_addrs(&(server.host.as_str(), server.port)).map_err(|e| format!("can't resolve {}: {e}", server.host))?;
        let mut last = format!("{} has no address", server.host);
        let mut tcp = None;
        for address in addresses {
            match TcpStream::connect_timeout(&address, TIMEOUT) {
                Ok(s) => {
                    tcp = Some(s);
                    break;
                }
                Err(e) => last = format!("can't connect to {address}: {e}"),
            }
        }
        let tcp = tcp.ok_or(last)?;
        tcp.set_read_timeout(Some(TIMEOUT)).map_err(|e| e.to_string())?;
        tcp.set_write_timeout(Some(TIMEOUT)).map_err(|e| e.to_string())?;
        let _ = tcp.set_nodelay(true);
        let stream = if server.tls {
            #[cfg(feature = "http2")]
            {
                let config = crate::log::syslog::tls_config(ca_file, "", "")?;
                let name = rustls::pki_types::ServerName::try_from(server.host.clone()).map_err(|e| format!("{}: {e}", server.host))?;
                let conn = rustls::ClientConnection::new(config, name).map_err(|e| e.to_string())?;
                let mut tls = rustls::StreamOwned::new(conn, tcp);
                // Finish the handshake now, so a certificate problem is
                // reported as one instead of as a failed bind.
                while tls.conn.is_handshaking() {
                    tls.conn.complete_io(&mut tls.sock).map_err(|e| format!("TLS with {}: {e}", server.host))?;
                }
                Stream::Tls(Box::new(tls))
            }
            #[cfg(not(feature = "http2"))]
            {
                let _ = ca_file;
                return Err("ldaps:// needs a build with TLS".to_string());
            }
        } else {
            Stream::Plain(tcp)
        };
        Ok(Connection { stream, next_id: 1, buffer: Vec::new() })
    }

    fn send(&mut self, bytes: &[u8]) -> Result<(), String> {
        self.stream.write_all(bytes).and_then(|_| self.stream.flush()).map_err(|e| format!("can't send to the LDAP server: {e}"))
    }

    /// The next message from the server.
    fn receive(&mut self) -> Result<Message, String> {
        loop {
            if let Some((_, header, len)) = ber::head(&self.buffer)? {
                if header + len > MAX_MESSAGE {
                    return Err(format!("an LDAP message over {MAX_MESSAGE} bytes"));
                }
                if self.buffer.len() >= header + len {
                    let rest = self.buffer.split_off(header + len);
                    let message = std::mem::replace(&mut self.buffer, rest);
                    return decode_message(&message);
                }
            }
            let mut chunk = [0u8; 16 * 1024];
            match self.stream.read(&mut chunk) {
                Ok(0) => return Err("the LDAP server closed the connection".to_string()),
                Ok(n) => self.buffer.extend_from_slice(&chunk[..n]),
                Err(e) => return Err(format!("reading from the LDAP server: {e}")),
            }
        }
    }

    fn id(&mut self) -> u64 {
        let id = self.next_id;
        self.next_id += 1;
        id
    }

    /// A simple bind; `Ok(false)` for invalid credentials.
    fn bind(&mut self, dn: &str, password: &str) -> Result<bool, String> {
        let id = self.id();
        self.send(&bind_request(id, dn, password))?;
        loop {
            match self.receive()? {
                Message::BindResponse { id: got, code, diagnostic } if got == id => {
                    return match code {
                        SUCCESS => Ok(true),
                        INVALID_CREDENTIALS => Ok(false),
                        _ => Err(format!("bind as {dn:?} failed: result {code} {diagnostic}")),
                    };
                }
                Message::Extended { id: 0, diagnostic, .. } => return Err(format!("the LDAP server ended the session: {diagnostic}")),
                _ => {}
            }
        }
    }

    /// Entries under `base` matching `filter`, with `attributes`.
    fn search(&mut self, base: &str, filter: &str, attributes: &[&str], size_limit: u64) -> Result<Vec<(String, Vec<(String, Vec<Vec<u8>>)>)>, String> {
        let encoded = filter::encode(filter)?;
        let id = self.id();
        self.send(&search_request(id, base, &encoded, attributes, size_limit))?;
        let mut entries = Vec::new();
        loop {
            match self.receive()? {
                Message::SearchEntry { id: got, dn, attributes } if got == id => entries.push((dn, attributes)),
                Message::SearchDone { id: got, code, diagnostic } if got == id => {
                    return match code {
                        SUCCESS | SIZE_LIMIT_EXCEEDED => Ok(entries),
                        _ => Err(format!("search of {base:?} failed: result {code} {diagnostic}")),
                    };
                }
                Message::Extended { id: 0, diagnostic, .. } => return Err(format!("the LDAP server ended the session: {diagnostic}")),
                _ => {}
            }
        }
    }

    fn sign_in(&mut self, config: &LdapConfig, username: &str, password: &str) -> Result<LdapUser, Failure> {
        let unavailable = Failure::Unavailable;
        if !config.bind_dn.is_empty() && !self.bind(&config.bind_dn, &config.bind_password).map_err(unavailable)? {
            return Err(Failure::Unavailable(format!("the service account {:?} was refused: check ldap_bind_password_env", config.bind_dn)));
        }
        let user_filter = filter::fill(&config.user_filter, &[("username", username)]);
        let attributes = [config.group_attribute.as_str(), "mail", "uid", "sAMAccountName", "userPrincipalName"];
        let entries = self.search(&config.user_base, &user_filter, &attributes, 2).map_err(unavailable)?;
        // None, or ambiguous: either way nobody signs in.
        let [(dn, attrs)] = entries.as_slice() else {
            return Err(Failure::Credentials);
        };
        let values = |name: &str| -> Vec<String> {
            attrs.iter().filter(|(n, _)| n.eq_ignore_ascii_case(name)).flat_map(|(_, v)| v.iter().map(|b| String::from_utf8_lossy(b).into_owned())).collect()
        };
        let mut groups = Vec::new();
        for group in values(&config.group_attribute) {
            push_group(&mut groups, &group);
        }
        if !config.group_base.is_empty() {
            let group_filter = filter::fill(&config.group_filter, &[("dn", dn), ("username", username)]);
            for (group_dn, _) in self.search(&config.group_base, &group_filter, &["1.1"], 0).map_err(unavailable)? {
                push_group(&mut groups, &group_dn);
            }
        }
        // The password is checked last, on the same connection: a bind
        // failure says nothing about whether the user exists.
        if !self.bind(dn, password).map_err(unavailable)? {
            return Err(Failure::Credentials);
        }
        Ok(LdapUser { dn: dn.clone(), username: username.to_string(), email: values("mail").into_iter().next(), groups })
    }

    fn unbind(&mut self) {
        let id = self.id();
        let _ = self.send(&ber::constructed(ber::SEQUENCE, &[ber::integer(ber::INTEGER, id), ber::tlv(0x42, &[])]));
    }
}

/// A group's DN and its first RDN's value (`cn=ops,ou=groups,…` → `ops`).
fn push_group(groups: &mut Vec<String>, dn: &str) {
    let dn = dn.trim();
    if dn.is_empty() {
        return;
    }
    if let Some(name) = first_rdn_value(dn) {
        if !groups.iter().any(|g| g.eq_ignore_ascii_case(&name)) {
            groups.push(name);
        }
    }
    if !groups.iter().any(|g| g.eq_ignore_ascii_case(dn)) {
        groups.push(dn.to_string());
    }
}

/// The value of a DN's first RDN, unescaped (`\,` → `,`).
pub fn first_rdn_value(dn: &str) -> Option<String> {
    let (_, value) = dn.split_once('=')?;
    let mut out = String::new();
    let mut chars = value.chars();
    while let Some(c) = chars.next() {
        match c {
            '\\' => out.push(chars.next()?),
            ',' | '+' => break,
            c => out.push(c),
        }
    }
    let out = out.trim().to_string();
    (!out.is_empty()).then_some(out)
}

#[cfg(test)]
pub(crate) mod tests;
