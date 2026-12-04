use super::*;
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" ")
}

#[test]
fn filters_encode_as_rfc_4511_ber() {
    // Equality: [3] { "uid", "ann" }.
    assert_eq!(hex(&filter::encode("(uid=ann)").unwrap()), "a3 0a 04 03 75 69 64 04 03 61 6e 6e");
    // Presence: [7] "objectClass", primitive.
    assert_eq!(hex(&filter::encode("(objectClass=*)").unwrap()), "87 0b 6f 62 6a 65 63 74 43 6c 61 73 73");
    // And, not.
    assert_eq!(hex(&filter::encode("(&(a=b)(!(c=d)))").unwrap()), "a0 12 a3 06 04 01 61 04 01 62 a2 08 a3 06 04 01 63 04 01 64");
    // Substrings: initial, any, final.
    assert_eq!(hex(&filter::encode("(cn=a*b*c)").unwrap()), "a4 0f 04 02 63 6e 30 09 80 01 61 81 01 62 82 01 63");
    // Escapes decode to bytes.
    assert_eq!(hex(&filter::encode(r"(cn=a\2ab)").unwrap()), "a3 09 04 02 63 6e 04 03 61 2a 62");
    assert_eq!(hex(&filter::encode("(|(x>=1)(y<=2))").unwrap()), "a1 10 a5 06 04 01 78 04 01 31 a6 06 04 01 79 04 01 32");
}

#[test]
fn bad_filters_are_refused() {
    for bad in ["uid=ann", "(uid=ann", "(=ann)", "(uid ann)", "(&)", "(uid=a(b)", r"(uid=\zz)", "(uid=ann))"] {
        assert!(filter::encode(bad).is_err(), "{bad} should be refused");
    }
    let deep = format!("{}(a=b){}", "(!".repeat(40), ")".repeat(40));
    assert!(filter::encode(&deep).unwrap_err().contains("nested deeper"));
    let ok = format!("{}(a=b){}", "(!".repeat(20), ")".repeat(20));
    assert!(filter::encode(&ok).is_ok());
}

#[test]
fn usernames_are_escaped_into_filters() {
    assert_eq!(filter::escape("a*)(uid=*"), r"a\2a\29\28uid=\2a");
    assert_eq!(filter::escape("ann\\\0"), r"ann\5c\00");
    assert_eq!(filter::escape("zoë"), "zoë");
    // An injection attempt stays one equality match on the whole string.
    let filled = filter::fill("(uid={username})", &[("username", "*)(objectClass=*")]);
    assert_eq!(filled, r"(uid=\2a\29\28objectClass=\2a)");
    assert_eq!(&filter::encode(&filled).unwrap()[..1], &[0xa3]);
    // One pass: a value that reads like another placeholder stays text.
    assert_eq!(filter::fill("(&(member={dn})(uid={username}))", &[("dn", "{username}"), ("username", "ann")]), "(&(member={username})(uid=ann))");
    assert_eq!(filter::fill("(cn={other})", &[("dn", "x")]), "(cn={other})");
}

#[test]
fn integers_and_lengths_encode_minimally() {
    assert_eq!(hex(&ber::integer(ber::INTEGER, 0)), "02 01 00");
    assert_eq!(hex(&ber::integer(ber::INTEGER, 127)), "02 01 7f");
    assert_eq!(hex(&ber::integer(ber::INTEGER, 128)), "02 02 00 80");
    assert_eq!(hex(&ber::integer(ber::INTEGER, 65536)), "02 03 01 00 00");
    let long = ber::tlv(ber::OCTET_STRING, &[0u8; 300]);
    assert_eq!(hex(&long[..4]), "04 82 01 2c");
    assert_eq!(ber::head(&long).unwrap(), Some((ber::OCTET_STRING, 4, 300)));
    assert_eq!(ber::head(&[0x30]).unwrap(), None, "incomplete");
    assert!(ber::head(&[0x30, 0x80]).is_err(), "indefinite length");
    assert!(ber::head(&[0x30, 0x85, 1, 1, 1, 1, 1]).is_err(), "too long");
    assert!(ber::head(&[0x1f, 0x01]).is_err(), "multi-byte tag");
}

#[test]
fn requests_encode_as_ldapsearch_sends_them() {
    // A simple bind, as `ldapsearch -x -D cn=admin -w secret` sends it.
    assert_eq!(
        hex(&bind_request(1, "cn=admin", "secret")),
        "30 1a 02 01 01 60 15 02 01 03 04 08 63 6e 3d 61 64 6d 69 6e 80 06 73 65 63 72 65 74"
    );
    let search = search_request(2, "dc=x", &filter::encode("(uid=a)").unwrap(), &["mail"], 2);
    let decoded = ber::Reader::new(&search).expect(ber::SEQUENCE).unwrap();
    let mut r = ber::Reader::new(decoded);
    assert_eq!(r.integer(ber::INTEGER).unwrap(), 2);
    let mut op = ber::Reader::new(r.expect(0x63).unwrap());
    assert_eq!(op.expect(ber::OCTET_STRING).unwrap(), b"dc=x");
    assert_eq!(op.integer(ber::ENUMERATED).unwrap(), 2, "wholeSubtree");
}

#[test]
fn responses_decode() {
    // BindResponse, invalidCredentials.
    let bind = ber::constructed(ber::SEQUENCE, &[ber::integer(ber::INTEGER, 7), ber::constructed(0x61, &[ber::integer(ber::ENUMERATED, 49), ber::octets(4, b""), ber::octets(4, b"bad")])]);
    assert_eq!(decode_message(&bind).unwrap(), Message::BindResponse { id: 7, code: 49, diagnostic: "bad".into() });
    let entry = entry_message(3, "uid=ann,dc=x", &[("memberOf", &["cn=ops,dc=x", "cn=dev,dc=x"]), ("mail", &["ann@x.test"])]);
    match decode_message(&entry).unwrap() {
        Message::SearchEntry { id, dn, attributes } => {
            assert_eq!((id, dn.as_str()), (3, "uid=ann,dc=x"));
            assert_eq!(attributes[0].1, vec![b"cn=ops,dc=x".to_vec(), b"cn=dev,dc=x".to_vec()]);
        }
        other => panic!("{other:?}"),
    }
    for bad in [&b""[..], &[0x30, 0x03, 0x02, 0x01], &[0x30, 0x02, 0x04, 0x00], &entry[..entry.len() - 1]] {
        assert!(decode_message(bad).is_err(), "{bad:?}");
    }
}

#[test]
fn group_names_are_their_first_rdn_and_their_dn() {
    assert_eq!(first_rdn_value("cn=rws-admins,ou=groups,dc=example,dc=com").as_deref(), Some("rws-admins"));
    assert_eq!(first_rdn_value(r"CN=Ops\, Europe,OU=Groups,DC=corp").as_deref(), Some("Ops, Europe"));
    assert_eq!(first_rdn_value("no-equals"), None);
    let mut groups = Vec::new();
    push_group(&mut groups, "cn=ops,dc=x");
    push_group(&mut groups, "CN=OPS,dc=x");
    assert_eq!(groups, vec!["ops", "cn=ops,dc=x"]);
}

#[test]
fn servers_parse() {
    assert_eq!(Server::parse("ldap://dir.example.com").unwrap(), Server { tls: false, host: "dir.example.com".into(), port: 389 });
    assert_eq!(Server::parse("ldap://[::1]:1389/").unwrap(), Server { tls: false, host: "::1".into(), port: 1389 });
    #[cfg(feature = "http2")]
    assert_eq!(Server::parse("ldaps://dc1:3269").unwrap().port, 3269);
    #[cfg(feature = "http2")]
    assert_eq!(Server::parse("ldaps://dc1").unwrap().port, 636);
    for bad in ["http://x", "ldap://", "ldap://x:0", "ldap://x:port", "ldap://[::1"] {
        assert!(Server::parse(bad).is_err(), "{bad}");
    }
}

fn settings(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: Vec<(String, String)> = pairs.iter().map(|(k, v)| (k.to_string(), v.to_string())).collect();
    move |key| map.iter().rev().find(|(k, _)| k == key).map(|(_, v)| v.clone())
}

#[test]
fn settings_are_checked() {
    let none = |_: &str| None;
    assert_eq!(LdapConfig::from(&settings(&[]), &none).unwrap(), None);
    let base = [(RWS_CONFIG_ADMIN_LDAP_URL, "ldap://127.0.0.1:1"), (RWS_CONFIG_ADMIN_LDAP_USER_BASE, "dc=x"), (RWS_CONFIG_ADMIN_LDAP_ROLES, "ops=operator")];
    let config = LdapConfig::from(&settings(&base), &none).unwrap().unwrap();
    assert_eq!((config.user_filter.as_str(), config.group_attribute.as_str()), (DEFAULT_USER_FILTER, DEFAULT_GROUP_ATTRIBUTE));
    let with = |extra: &[(&str, &str)]| {
        let mut all = base.to_vec();
        all.extend_from_slice(extra);
        LdapConfig::from(&settings(&all), &|name| (name == "PW").then(|| "s3cret".to_string()))
    };
    assert!(with(&[(RWS_CONFIG_ADMIN_LDAP_ROLES, "")]).unwrap_err().contains("ldap_roles"));
    assert!(with(&[(RWS_CONFIG_ADMIN_LDAP_USER_BASE, "")]).unwrap_err().contains("ldap_user_base"));
    assert!(with(&[(RWS_CONFIG_ADMIN_LDAP_USER_FILTER, "(uid=ann)")]).unwrap_err().contains("{username}"));
    assert!(with(&[(RWS_CONFIG_ADMIN_LDAP_USER_FILTER, "(uid={username}")]).is_err());
    assert!(with(&[(RWS_CONFIG_ADMIN_LDAP_BIND_DN, "cn=svc")]).unwrap_err().contains("ldap_bind_password_env"));
    assert!(with(&[(RWS_CONFIG_ADMIN_LDAP_BIND_DN, "cn=svc"), (RWS_CONFIG_ADMIN_LDAP_BIND_PASSWORD_ENV, "UNSET")]).unwrap_err().contains("UNSET"));
    let svc = with(&[(RWS_CONFIG_ADMIN_LDAP_BIND_DN, "cn=svc"), (RWS_CONFIG_ADMIN_LDAP_BIND_PASSWORD_ENV, "PW")]).unwrap().unwrap();
    assert_eq!(svc.bind_password, "s3cret");
    assert!(!format!("{svc:?}").contains("s3cret"), "Debug hides the password");
    assert!(with(&[(RWS_CONFIG_ADMIN_LDAP_URL, "ldap://a ldap://b:1389")]).unwrap().unwrap().urls.len() == 2);
    assert!(with(&[(RWS_CONFIG_ADMIN_LDAP_URL, "ftp://a")]).is_err());
}

// ── A stand-in directory, enough to drive a sign-in ──────────────────────────

fn entry_message(id: u64, dn: &str, attrs: &[(&str, &[&str])]) -> Vec<u8> {
    let attrs: Vec<Vec<u8>> = attrs
        .iter()
        .map(|(name, values)| {
            let values: Vec<Vec<u8>> = values.iter().map(|v| ber::octets(4, v.as_bytes())).collect();
            ber::constructed(ber::SEQUENCE, &[ber::octets(4, name.as_bytes()), ber::constructed(ber::SET, &values)])
        })
        .collect();
    ber::constructed(ber::SEQUENCE, &[ber::integer(ber::INTEGER, id), ber::constructed(0x64, &[ber::octets(4, dn.as_bytes()), ber::constructed(ber::SEQUENCE, &attrs)])])
}

fn result_message(id: u64, tag: u8, code: u64) -> Vec<u8> {
    ber::constructed(ber::SEQUENCE, &[ber::integer(ber::INTEGER, id), ber::constructed(tag, &[ber::integer(ber::ENUMERATED, code), ber::octets(4, b""), ber::octets(4, b"")])])
}

/// What the directory saw: binds as (dn, password), searches as (base, filter bytes).
#[derive(Default)]
pub(crate) struct Seen {
    binds: Vec<(String, String)>,
    searches: Vec<(String, Vec<u8>)>,
}

/// One connection: `ann` (password `pw`) in `ops`; `svc`/`svcpw` may bind;
/// a search of `ou=groups` finds `cn=shop-team`. `twins` makes the user
/// search return two entries.
pub(crate) fn directory(twins: bool) -> (String, Arc<Mutex<Seen>>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ldap://{}", listener.local_addr().unwrap());
    let seen = Arc::new(Mutex::new(Seen::default()));
    let log = Arc::clone(&seen);
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut buffer = Vec::new();
        loop {
            let Ok(Some((_, header, len))) = ber::head(&buffer) else {
                let mut chunk = [0u8; 4096];
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => return,
                    Ok(n) => buffer.extend_from_slice(&chunk[..n]),
                }
                continue;
            };
            if buffer.len() < header + len {
                let mut chunk = [0u8; 4096];
                match stream.read(&mut chunk) {
                    Ok(0) | Err(_) => return,
                    Ok(n) => buffer.extend_from_slice(&chunk[..n]),
                }
                continue;
            }
            let message: Vec<u8> = buffer.drain(..header + len).collect();
            let mut fields = ber::Reader::new(ber::Reader::new(&message).expect(ber::SEQUENCE).unwrap());
            let id = fields.integer(ber::INTEGER).unwrap();
            let (tag, op) = fields.next().unwrap();
            let mut op = ber::Reader::new(op);
            let reply = match tag {
                0x60 => {
                    op.integer(ber::INTEGER).unwrap();
                    let dn = String::from_utf8_lossy(op.expect(4).unwrap()).into_owned();
                    let password = String::from_utf8_lossy(op.expect(0x80).unwrap()).into_owned();
                    let ok = matches!((dn.as_str(), password.as_str()), ("uid=ann,ou=people,dc=x", "pw") | ("cn=svc,dc=x", "svcpw"));
                    log.lock().unwrap().binds.push((dn, password));
                    result_message(id, 0x61, if ok { 0 } else { 49 })
                }
                0x63 => {
                    let base = String::from_utf8_lossy(op.expect(4).unwrap()).into_owned();
                    for _ in 0..5 {
                        op.next().unwrap();
                    }
                    let (_, filter) = op.next().unwrap();
                    let filter = ber::tlv(0xa3, filter);
                    log.lock().unwrap().searches.push((base.clone(), filter.clone()));
                    let mut out = Vec::new();
                    if base == "ou=groups,dc=x" {
                        out.extend(entry_message(id, "cn=shop-team,ou=groups,dc=x", &[]));
                    } else if filter.windows(3).any(|w| w == b"ann") {
                        out.extend(entry_message(id, "uid=ann,ou=people,dc=x", &[("memberOf", &["cn=ops,ou=groups,dc=x"]), ("mail", &["ann@example.test"])]));
                        if twins {
                            out.extend(entry_message(id, "uid=ann,ou=other,dc=x", &[]));
                        }
                    }
                    out.extend(result_message(id, 0x65, 0));
                    out
                }
                0x42 => return,
                _ => result_message(id, 0x61, 2),
            };
            stream.write_all(&reply).unwrap();
        }
    });
    (url, seen)
}

pub(crate) fn config(url: &str) -> LdapConfig {
    LdapConfig::from(
        &settings(&[(RWS_CONFIG_ADMIN_LDAP_URL, url), (RWS_CONFIG_ADMIN_LDAP_USER_BASE, "ou=people,dc=x"), (RWS_CONFIG_ADMIN_LDAP_ROLES, "ops=operator, shop-team=admin@shop.example.com")]),
        &|_| None,
    )
    .unwrap()
    .unwrap()
}

#[test]
fn a_sign_in_searches_then_binds_as_the_user() {
    let (url, seen) = directory(false);
    let user = authenticate(&config(&url), "ann", "pw").unwrap();
    assert_eq!(user.dn, "uid=ann,ou=people,dc=x");
    assert_eq!(user.email.as_deref(), Some("ann@example.test"));
    assert_eq!(user.groups, vec!["ops", "cn=ops,ou=groups,dc=x"]);
    assert_eq!(user.grants(&config(&url).roles).label(), "operator");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.binds, vec![("uid=ann,ou=people,dc=x".to_string(), "pw".to_string())], "anonymous search, then the user's bind");
    assert_eq!(seen.searches[0].0, "ou=people,dc=x");
}

#[test]
fn a_wrong_password_is_refused() {
    let (url, _) = directory(false);
    assert_eq!(authenticate(&config(&url), "ann", "nope"), Err(Failure::Credentials));
}

#[test]
fn an_unknown_user_is_refused_without_a_bind() {
    let (url, seen) = directory(false);
    assert_eq!(authenticate(&config(&url), "bob", "pw"), Err(Failure::Credentials));
    assert!(seen.lock().unwrap().binds.is_empty());
}

#[test]
fn several_matching_entries_are_refused() {
    let (url, seen) = directory(true);
    assert_eq!(authenticate(&config(&url), "ann", "pw"), Err(Failure::Credentials));
    assert!(seen.lock().unwrap().binds.is_empty());
}

#[test]
fn an_empty_password_never_reaches_the_server() {
    // An LDAP bind with a DN and no password succeeds as an anonymous bind.
    let config = config("ldap://127.0.0.1:1");
    assert_eq!(authenticate(&config, "ann", ""), Err(Failure::Credentials));
    assert_eq!(authenticate(&config, "", "pw"), Err(Failure::Credentials));
    assert_eq!(authenticate(&config, "a\nb", "pw"), Err(Failure::Credentials));
}

#[test]
fn a_service_account_binds_first_and_groups_can_be_searched() {
    let (url, seen) = directory(false);
    let mut config = config(&url);
    config.bind_dn = "cn=svc,dc=x".into();
    config.bind_password = "svcpw".into();
    config.group_base = "ou=groups,dc=x".into();
    let user = authenticate(&config, "ann", "pw").unwrap();
    assert!(user.groups.contains(&"shop-team".to_string()));
    let grants = user.grants(&config.roles);
    assert_eq!(grants.label(), "operator, admin@shop.example.com");
    let seen = seen.lock().unwrap();
    assert_eq!(seen.binds[0].0, "cn=svc,dc=x");
    assert_eq!(seen.searches[1].0, "ou=groups,dc=x");
    let wanted = filter::encode(&filter::fill(DEFAULT_GROUP_FILTER, &[("dn", "uid=ann,ou=people,dc=x")])).unwrap();
    assert_eq!(seen.searches[1].1[2..], wanted[2..], "the group filter names the user's DN");
}

#[test]
fn a_refused_service_account_is_a_server_problem_not_a_wrong_password() {
    let (url, _) = directory(false);
    let mut config = config(&url);
    config.bind_dn = "cn=svc,dc=x".into();
    config.bind_password = "wrong".into();
    assert!(matches!(authenticate(&config, "ann", "pw"), Err(Failure::Unavailable(e)) if e.contains("service account")));
}

#[test]
fn an_unreachable_directory_is_unavailable() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("ldap://{}", listener.local_addr().unwrap());
    drop(listener);
    assert!(matches!(authenticate(&config(&url), "ann", "pw"), Err(Failure::Unavailable(_))));
}
