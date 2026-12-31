use std::env;
use crate::entry_point::command_line_args::{CommandLineArgument, override_environment_variables_from_command_line_args};
use crate::entry_point::Config;

#[test]
fn command_line_arg_port() {
    let _g = crate::test_env::lock();
    let command_line_arg_list = CommandLineArgument::get_command_line_arg_list();

    let argument = command_line_arg_list.get(0).unwrap();
    let hint = argument._hint.as_ref().unwrap();
    assert_eq!(argument.short_form, "p");
    assert_eq!(argument.long_form, "port");
    assert_eq!(argument.environment_variable, Config::RWS_CONFIG_PORT.to_string());
    assert_eq!(hint, "Port");

    CommandLineArgument::set_environment_variable(argument, "7888".to_string());

    let env_var = env::var(&argument.environment_variable).unwrap();
    assert_eq!(env_var, "7888");
}

#[test]
fn command_line_arg_ip() {
    let _g = crate::test_env::lock();
    let command_line_arg_list = CommandLineArgument::get_command_line_arg_list();

    let argument = command_line_arg_list.get(1).unwrap();
    let hint = argument._hint.as_ref().unwrap();
    assert_eq!(argument.short_form, "i");
    assert_eq!(argument.long_form, "ip");
    assert_eq!(argument.environment_variable, Config::RWS_CONFIG_IP.to_string());
    assert_eq!(hint, "IP or domain");

    CommandLineArgument::set_environment_variable(argument, "127.0.0.1".to_string());

    let env_var = env::var(&argument.environment_variable).unwrap();
    assert_eq!(env_var, "127.0.0.1");
}

#[test]
fn command_line_arg_thread_count() {
    let _g = crate::test_env::lock();
    let command_line_arg_list = CommandLineArgument::get_command_line_arg_list();

    let argument = command_line_arg_list.get(2).unwrap();
    let hint = argument._hint.as_ref().unwrap();
    assert_eq!(argument.short_form, "t");
    assert_eq!(argument.long_form, "thread-count");
    assert_eq!(argument.environment_variable, Config::RWS_CONFIG_THREAD_COUNT.to_string());
    assert_eq!(hint, "Number of threads");

    CommandLineArgument::set_environment_variable(argument, "200".to_string());

    let env_var = env::var(&argument.environment_variable).unwrap();
    assert_eq!(env_var, "200");
}

#[test]
fn command_line_arg_request_allocation_size() {
    let _g = crate::test_env::lock();
    let command_line_arg_list = CommandLineArgument::get_command_line_arg_list();

    let argument = command_line_arg_list.get(10).unwrap();
    let hint = argument._hint.as_ref().unwrap();
    assert_eq!(argument.short_form, "r");
    assert_eq!(argument.long_form, "request-allocation-size-in-bytes");
    assert_eq!(argument.environment_variable, Config::RWS_CONFIG_REQUEST_ALLOCATION_SIZE_IN_BYTES.to_string());
    assert_eq!(hint, "In bytes, how much memory to allocate for each request");

    CommandLineArgument::set_environment_variable(argument, "10000".to_string());

    let env_var = env::var(&argument.environment_variable).unwrap();
    assert_eq!(env_var, "10000");
}

#[test]
fn command_line_arg_thread_cors_allow_all() {
    let _g = crate::test_env::lock();
    let command_line_arg_list = CommandLineArgument::get_command_line_arg_list();

    let argument = command_line_arg_list.get(3).unwrap();
    let hint = argument._hint.as_ref().unwrap();
    assert_eq!(argument.short_form, "a");
    assert_eq!(argument.long_form, "cors-allow-all");
    assert_eq!(argument.environment_variable, Config::RWS_CONFIG_CORS_ALLOW_ALL.to_string());
    assert_eq!(hint, "If set to true, will allow all CORS requests, other CORS properties will be ignored");

    CommandLineArgument::set_environment_variable(argument, "true".to_string());

    let env_var = env::var(&argument.environment_variable).unwrap();
    assert_eq!(env_var, "true");
}

#[test]
fn command_line_arg_thread_cors_allow_origins() {
    let _g = crate::test_env::lock();
    let command_line_arg_list = CommandLineArgument::get_command_line_arg_list();

    let argument = command_line_arg_list.get(4).unwrap();
    let hint = argument._hint.as_ref().unwrap();
    assert_eq!(argument.short_form, "o");
    assert_eq!(argument.long_form, "cors-allow-origins");
    assert_eq!(argument.environment_variable, Config::RWS_CONFIG_CORS_ALLOW_ORIGINS.to_string());
    assert_eq!(hint, "Comma separated list of allowed origins, example: https://foo.example,https://bar.example");

    CommandLineArgument::set_environment_variable(argument, "https://foo.example,https://bar.example".to_string());

    let env_var = env::var(&argument.environment_variable).unwrap();
    assert_eq!(env_var, "https://foo.example,https://bar.example");
}

#[test]
fn command_line_arg_thread_cors_allow_methods() {
    let _g = crate::test_env::lock();
    let command_line_arg_list = CommandLineArgument::get_command_line_arg_list();

    let argument = command_line_arg_list.get(5).unwrap();
    let hint = argument._hint.as_ref().unwrap();
    assert_eq!(argument.short_form, "m");
    assert_eq!(argument.long_form, "cors-allow-methods");
    assert_eq!(argument.environment_variable, Config::RWS_CONFIG_CORS_ALLOW_METHODS.to_string());
    assert_eq!(hint, "Comma separated list of allowed methods, example: POST,PUT");

    CommandLineArgument::set_environment_variable(argument, "POST,PUT".to_string());

    let env_var = env::var(&argument.environment_variable).unwrap();
    assert_eq!(env_var, "POST,PUT");
}

#[test]
fn command_line_arg_thread_cors_allow_headers() {
    let _g = crate::test_env::lock();
    let command_line_arg_list = CommandLineArgument::get_command_line_arg_list();

    let argument = command_line_arg_list.get(6).unwrap();
    let hint = argument._hint.as_ref().unwrap();
    assert_eq!(argument.short_form, "h");
    assert_eq!(argument.long_form, "cors-allow-headers");
    assert_eq!(argument.environment_variable, Config::RWS_CONFIG_CORS_ALLOW_HEADERS.to_string());
    assert_eq!(hint, "Comma separated list of allowed request headers, in lowercase, example: content-type,x-custom-header");

    CommandLineArgument::set_environment_variable(argument, "content-type,x-custom-header".to_string());

    let env_var = env::var(&argument.environment_variable).unwrap();
    assert_eq!(env_var, "content-type,x-custom-header");
}

#[test]
fn command_line_arg_thread_cors_allow_credentials() {
    let _g = crate::test_env::lock();
    let command_line_arg_list = CommandLineArgument::get_command_line_arg_list();

    let argument = command_line_arg_list.get(7).unwrap();
    let hint = argument._hint.as_ref().unwrap();
    assert_eq!(argument.short_form, "c");
    assert_eq!(argument.long_form, "cors-allow-credentials");
    assert_eq!(argument.environment_variable, Config::RWS_CONFIG_CORS_ALLOW_CREDENTIALS.to_string());
    assert_eq!(hint, "If set to true, will allow to transmit credentials via CORS requests");

    CommandLineArgument::set_environment_variable(argument, "true".to_string());

    let env_var = env::var(&argument.environment_variable).unwrap();
    assert_eq!(env_var, "true");
}

#[test]
fn command_line_arg_thread_cors_expose_headers() {
    let _g = crate::test_env::lock();
    let command_line_arg_list = CommandLineArgument::get_command_line_arg_list();

    let argument = command_line_arg_list.get(8).unwrap();
    let hint = argument._hint.as_ref().unwrap();
    assert_eq!(argument.short_form, "e");
    assert_eq!(argument.long_form, "cors-expose-headers");
    assert_eq!(argument.environment_variable, Config::RWS_CONFIG_CORS_EXPOSE_HEADERS.to_string());
    assert_eq!(hint, "Comma separated list of allowed response headers, in lowercase, example: content-type,x-custom-header");

    CommandLineArgument::set_environment_variable(argument, "content-type,x-custom-header".to_string());

    let env_var = env::var(&argument.environment_variable).unwrap();
    assert_eq!(env_var, "content-type,x-custom-header");
}

#[test]
fn command_line_arg_thread_cors_max_age() {
    let _g = crate::test_env::lock();
    let command_line_arg_list = CommandLineArgument::get_command_line_arg_list();

    let argument = command_line_arg_list.get(9).unwrap();
    let hint = argument._hint.as_ref().unwrap();
    assert_eq!(argument.short_form, "g");
    assert_eq!(argument.long_form, "cors-max-age");
    assert_eq!(argument.environment_variable, Config::RWS_CONFIG_CORS_MAX_AGE.to_string());
    assert_eq!(hint, "How long results of preflight requests can be cached (in seconds)");

    CommandLineArgument::set_environment_variable(argument, "86400".to_string());

    let env_var = env::var(&argument.environment_variable).unwrap();
    assert_eq!(env_var, "86400");
}

#[test]
fn parse() {
    let _g = crate::test_env::lock();
    let args_vec_as_str : Vec<&str> = "-i=127.0.0.1 -p=7777 -t=100 -a=false -o=https://foo.example,https://bar.example -m=GET,POST,PUT,DELETE -h=content-type,x-custom-header -c=true -e=content-type,x-custom-header -g=86400"
        .split_whitespace()
        .collect::<Vec<&str>>();

    let _args_vec_as_string : Vec<String> = args_vec_as_str.iter().map(|str| str.to_string()).collect::<Vec<String>>();

    let predefined_arguments_list = CommandLineArgument::get_command_line_arg_list();
    let _args_list : Vec<CommandLineArgument> = CommandLineArgument::_parse(_args_vec_as_string, predefined_arguments_list);

    let env_var = env::var(Config::RWS_CONFIG_CORS_MAX_AGE).unwrap();
    assert_eq!(env_var, "86400");

    let env_var = env::var(Config::RWS_CONFIG_CORS_EXPOSE_HEADERS).unwrap();
    assert_eq!(env_var, "content-type,x-custom-header");

    let env_var = env::var(Config::RWS_CONFIG_CORS_ALLOW_CREDENTIALS).unwrap();
    assert_eq!(env_var, "true");

    let env_var = env::var(Config::RWS_CONFIG_CORS_ALLOW_HEADERS).unwrap();
    assert_eq!(env_var, "content-type,x-custom-header");

    let env_var = env::var(Config::RWS_CONFIG_CORS_ALLOW_METHODS).unwrap();
    assert_eq!(env_var, "GET,POST,PUT,DELETE");

    let env_var = env::var(Config::RWS_CONFIG_CORS_ALLOW_ORIGINS).unwrap();
    assert_eq!(env_var, "https://foo.example,https://bar.example");

    let env_var = env::var(Config::RWS_CONFIG_CORS_ALLOW_ALL).unwrap();
    assert_eq!(env_var, "false");

    let env_var = env::var(Config::RWS_CONFIG_THREAD_COUNT).unwrap();
    assert_eq!(env_var, "100");

    let env_var = env::var(Config::RWS_CONFIG_PORT).unwrap();
    assert_eq!(env_var, "7777");

    let env_var = env::var(Config::RWS_CONFIG_IP).unwrap();
    assert_eq!(env_var, "127.0.0.1");
}

#[test]
fn parse_long_form() {
    let _g = crate::test_env::lock();
    let args_vec_as_str : Vec<&str> = "--ip=127.0.0.1 --port=7777 --thread-count=100 --cors-allow-all=false --cors-allow-origins=https://foo.example,https://bar.example --cors-allow-methods=GET,POST,PUT,DELETE --cors-allow-headers=content-type,x-custom-header --cors-allow-credentials=true --cors-expose-headers=content-type,x-custom-header --cors-max-age=86400"
        .split_whitespace()
        .collect::<Vec<&str>>();

    let _args_vec_as_string : Vec<String> = args_vec_as_str.iter().map(|str| str.to_string()).collect::<Vec<String>>();

    let predefined_arguments_list = CommandLineArgument::get_command_line_arg_list();
    let _args_list : Vec<CommandLineArgument> = CommandLineArgument::_parse(_args_vec_as_string, predefined_arguments_list);

    let env_var = env::var(Config::RWS_CONFIG_CORS_MAX_AGE).unwrap();
    assert_eq!(env_var, "86400");

    let env_var = env::var(Config::RWS_CONFIG_CORS_EXPOSE_HEADERS).unwrap();
    assert_eq!(env_var, "content-type,x-custom-header");

    let env_var = env::var(Config::RWS_CONFIG_CORS_ALLOW_CREDENTIALS).unwrap();
    assert_eq!(env_var, "true");

    let env_var = env::var(Config::RWS_CONFIG_CORS_ALLOW_HEADERS).unwrap();
    assert_eq!(env_var, "content-type,x-custom-header");

    let env_var = env::var(Config::RWS_CONFIG_CORS_ALLOW_METHODS).unwrap();
    assert_eq!(env_var, "GET,POST,PUT,DELETE");

    let env_var = env::var(Config::RWS_CONFIG_CORS_ALLOW_ORIGINS).unwrap();
    assert_eq!(env_var, "https://foo.example,https://bar.example");

    let env_var = env::var(Config::RWS_CONFIG_CORS_ALLOW_ALL).unwrap();
    assert_eq!(env_var, "false");

    let env_var = env::var(Config::RWS_CONFIG_THREAD_COUNT).unwrap();
    assert_eq!(env_var, "100");

    let env_var = env::var(Config::RWS_CONFIG_PORT).unwrap();
    assert_eq!(env_var, "7777");

    let env_var = env::var(Config::RWS_CONFIG_IP).unwrap();
    assert_eq!(env_var, "127.0.0.1");
}

#[test]
fn _override() {
    let _g = crate::test_env::lock();
    override_environment_variables_from_command_line_args()
}

fn args(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn informational_flag_version_long_and_short() {
    use crate::entry_point::command_line_args::informational_flag_output;
    // `fips` (on with --all-features) labels the build.
    let expected = format!("rws {}{}\n", env!("CARGO_PKG_VERSION"), if cfg!(feature = "fips") { " (FIPS)" } else { "" });
    assert_eq!(Some(expected.clone()), informational_flag_output(&args(&["rws", "--version"])));
    assert_eq!(Some(expected), informational_flag_output(&args(&["rws", "--port=80", "-V"])));
}

#[test]
fn informational_flag_help_lists_every_option_and_env_var() {
    use crate::entry_point::command_line_args::informational_flag_output;
    let help = informational_flag_output(&args(&["rws", "--help"])).unwrap();
    for argument in CommandLineArgument::get_command_line_arg_list() {
        assert!(help.contains(&format!("--{}=", argument.long_form)), "missing --{}", argument.long_form);
        assert!(help.contains(&argument.environment_variable), "missing {}", argument.environment_variable);
    }
    assert!(help.contains("--version"));
    assert!(help.contains("ctl <command>") && help.contains("gen model|route|migration|test"), "the subcommands are listed");
}

#[test]
fn informational_flag_absent_starts_server_normally() {
    use crate::entry_point::command_line_args::informational_flag_output;
    assert_eq!(None, informational_flag_output(&args(&["rws"])));
    assert_eq!(None, informational_flag_output(&args(&["rws", "--port=7979", "-h=content-type"])));
    // The program name itself is never treated as a flag.
    assert_eq!(None, informational_flag_output(&args(&["--version"])));
}

#[test]
fn config_file_acme_section_and_redirect_port_reach_the_environment() {
    let _g = crate::test_env::lock();
    let toml = "http_redirect_port = 80\n\n[acme]\ndomains = [\"example.com\", \"www.example.com\"]\nemail = \"ops@example.com\"\nca_file = \"/etc/rws/ca.pem\"\n";
    crate::entry_point::config_file::read_config_file(std::io::Cursor::new(toml.as_bytes()), String::new()).unwrap();
    let redirect = env::var(Config::RWS_CONFIG_HTTP_REDIRECT_PORT).unwrap();
    let domains = env::var(Config::RWS_CONFIG_ACME_DOMAINS).unwrap();
    let email = env::var(Config::RWS_CONFIG_ACME_EMAIL).unwrap();
    let ca_file = env::var(Config::RWS_CONFIG_ACME_CA_FILE).unwrap();
    for var in [Config::RWS_CONFIG_HTTP_REDIRECT_PORT, Config::RWS_CONFIG_ACME_DOMAINS,
                Config::RWS_CONFIG_ACME_EMAIL, Config::RWS_CONFIG_ACME_CA_FILE] {
        env::set_var(var, "");
    }
    assert_eq!("80", redirect);
    assert_eq!("example.com,www.example.com", domains);
    assert_eq!("ops@example.com", email);
    assert_eq!("/etc/rws/ca.pem", ca_file);
}

#[test]
fn long_only_arguments_are_never_matched_by_a_bare_dash() {
    let _g = crate::test_env::lock();
    env::set_var(Config::RWS_CONFIG_ACME_EMAIL, "unchanged");
    CommandLineArgument::_parse(args(&["-=evil"]), CommandLineArgument::get_command_line_arg_list());
    let email = env::var(Config::RWS_CONFIG_ACME_EMAIL).unwrap();
    env::set_var(Config::RWS_CONFIG_ACME_EMAIL, "");
    assert_eq!("unchanged", email);
}

fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| s.to_string()).collect()
}

#[test]
fn space_separated_values_are_joined() {
    assert_eq!(
        super::joined_value_forms(&strings(&["rws", "-p", "8080", "--ip", "127.0.0.1", "-h", "--port=1"])),
        strings(&["rws", "--port=8080", "--ip=127.0.0.1", "-h", "--port=1"])
    );
    // A flag followed by another flag keeps its form.
    assert_eq!(super::joined_value_forms(&strings(&["rws", "-p", "--ip=x"])), strings(&["rws", "-p", "--ip=x"]));
}

#[test]
fn binary_arguments_are_checked() {
    let ok = |a: &[&str]| super::check_binary_args(&strings(a));
    assert!(ok(&["rws"]).is_ok());
    assert!(ok(&["rws", "--port=8080", "-p", "9", "--check", "x.toml", "--format=json", "--verbose", "-h=content-type"]).is_ok());
    assert!(ok(&["rws", "--bogus"]).unwrap_err().contains("unknown argument '--bogus'"));
    assert!(ok(&["rws", "help", "me"]).unwrap_err().contains("'me'"));
    assert!(ok(&["rws", "--prot=1"]).unwrap_err().contains("Did you mean --port?"));
    assert!(ok(&["rws", "--port"]).unwrap_err().contains("needs a value"));
}

#[test]
fn short_h_and_help_print_help() {
    for args in [&["rws", "-h"][..], &["rws", "help"][..], &["rws", "--help"][..]] {
        let text = super::informational_flag_output(&strings(args)).expect("help");
        assert!(text.starts_with("rws ") && text.contains("Usage:") && text.contains("Common options:"));
    }
    assert_eq!(super::informational_flag_output(&strings(&["rws", "-h=content-type"])), None);
}

/// #64: the serve-a-folder flow turns on the SPA fallback (and turns off the
/// listing) with a flag; both used to be unknown arguments.
#[test]
fn static_file_flags_are_accepted_and_shown_in_help() {
    let ok = |a: &[&str]| super::check_binary_args(&strings(a));
    assert!(ok(&["rws", "--spa-fallback=index.html", "--directory-listing=false"]).is_ok());
    let flags = super::CommandLineArgument::get_command_line_arg_list();
    let env_of = |long: &str| flags.iter().find(|f| f.long_form == long).map(|f| f.environment_variable.clone());
    assert_eq!(Some("RWS_CONFIG_SPA_FALLBACK".to_string()), env_of("spa-fallback"));
    assert_eq!(Some("RWS_CONFIG_DIRECTORY_LISTING".to_string()), env_of("directory-listing"));

    let help = super::informational_flag_output(&strings(&["rws", "--help"])).unwrap();
    let section = &help[help.find("Static files:").expect("a Static files section")..];
    assert!(section.contains("--spa-fallback=<value>") && section.contains("[env: RWS_CONFIG_SPA_FALLBACK]"), "{section}");
    assert!(section.contains("--directory-listing=<value>"), "{section}");
    assert!(help.contains("More settings have no flag"), "help says settings without a flag exist");
}

/// #64: an argument error no longer claims `--help` lists every option; it
/// points to where the settings without a flag are.
#[test]
fn argument_errors_point_to_settings_without_a_flag() {
    let err = super::check_binary_args(&strings(&["rws", "--spa-fallback-routes=/app"])).unwrap_err();
    assert!(!err.contains("lists every option"), "{err}");
    assert!(err.contains("https://rws8.tech/docs/configuration/env-vars/"), "{err}");
    assert!(err.contains("rws.config.toml or RWS_CONFIG_*"), "{err}");
    let err = super::check_binary_args(&strings(&["rws", "--port"])).unwrap_err();
    assert!(err.contains("needs a value") && err.contains("env-vars"), "{err}");
}
