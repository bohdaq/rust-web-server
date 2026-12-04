//! LDAP messages from a directory server and LDAP filters (#105). Must
//! never panic, loop or recurse without a bound.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    rust_web_server::admin::fuzz::ldap_message(data);
});
