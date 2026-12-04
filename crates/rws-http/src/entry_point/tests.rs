use crate::entry_point::{bootstrap, get_ip_port_thread_count, get_max_body_size, Config};

#[test]
fn base(){
    let _g = crate::test_env::lock();
    bootstrap();
    get_ip_port_thread_count();
}

#[test]
fn get_max_body_size_defaults_to_unlimited() {
    let _g = crate::test_env::lock();
    std::env::remove_var(Config::RWS_CONFIG_MAX_BODY_SIZE_IN_BYTES);
    assert_eq!(0, get_max_body_size());
}

#[test]
fn get_max_body_size_reads_env_var() {
    let _g = crate::test_env::lock();
    std::env::set_var(Config::RWS_CONFIG_MAX_BODY_SIZE_IN_BYTES, "1048576");
    assert_eq!(1048576, get_max_body_size());
    std::env::remove_var(Config::RWS_CONFIG_MAX_BODY_SIZE_IN_BYTES);
}

#[test]
fn get_max_body_size_falls_back_to_unlimited_on_unparseable_value() {
    let _g = crate::test_env::lock();
    std::env::set_var(Config::RWS_CONFIG_MAX_BODY_SIZE_IN_BYTES, "not-a-number");
    assert_eq!(0, get_max_body_size());
    std::env::remove_var(Config::RWS_CONFIG_MAX_BODY_SIZE_IN_BYTES);
}
#[test]
fn parse_spa_fallback_routes_sorts_longest_first_and_skips_bad_entries() {
    let routes = crate::entry_point::parse_spa_fallback_routes(
        " /cloud = cloud/index.html, /cloud/admin/=admin.html, nope, relative=x.html, /empty=, /=root.html",
    );
    assert_eq!(
        routes,
        vec![
            ("/cloud/admin".to_string(), "admin.html".to_string()),
            ("/cloud".to_string(), "cloud/index.html".to_string()),
            ("/".to_string(), "root.html".to_string()),
        ]
    );
    assert!(crate::entry_point::parse_spa_fallback_routes("").is_empty());
}

#[test]
fn default_port_takes_the_platform_port() {
    assert_eq!("8080", crate::entry_point::default_port(Some("8080")));
    assert_eq!("10000", crate::entry_point::default_port(Some(" 10000 ")));
}

#[test]
fn default_port_ignores_a_missing_or_invalid_platform_port() {
    use crate::entry_point::default_port;
    assert_eq!("7878", default_port(None));
    assert_eq!("7878", default_port(Some("")));
    assert_eq!("7878", default_port(Some("0")));
    assert_eq!("7878", default_port(Some("65536")));
    assert_eq!("7878", default_port(Some("http")));
}

#[test]
fn set_default_values_reads_port_only_when_rws_config_port_is_unset() {
    let _g = crate::test_env::lock();
    let saved = std::env::var(Config::RWS_CONFIG_PORT).ok();
    let saved_platform = std::env::var("PORT").ok();

    std::env::remove_var(Config::RWS_CONFIG_PORT);
    std::env::set_var("PORT", "8080");
    crate::entry_point::set_default_values();
    assert_eq!("8080", std::env::var(Config::RWS_CONFIG_PORT).unwrap());

    std::env::set_var(Config::RWS_CONFIG_PORT, "9000");
    crate::entry_point::set_default_values();
    assert_eq!("9000", std::env::var(Config::RWS_CONFIG_PORT).unwrap());

    match saved {
        Some(v) => std::env::set_var(Config::RWS_CONFIG_PORT, v),
        None => std::env::remove_var(Config::RWS_CONFIG_PORT),
    }
    match saved_platform {
        Some(v) => std::env::set_var("PORT", v),
        None => std::env::remove_var("PORT"),
    }
    crate::server_config::invalidate();
}
