//! configuration/cli-args.md lists exactly the flags the parser accepts
//! (#64: two settings shown as flags in the docs' examples had none, and
//! eleven real flags were missing from the page).

use std::collections::BTreeSet;

use crate::entry_point::command_line_args::CommandLineArgument;

const PAGE: &str = "docs/src/content/docs/configuration/cli-args.md";

/// `(long form, short form)` of every flag row in the page's tables: a row
/// starting with ``| `--name=`` (the short form from a `-x` cell, if any).
fn documented() -> BTreeSet<(String, String)> {
    let page = std::fs::read_to_string(PAGE).expect("run from the repository root");
    let mut flags = BTreeSet::new();
    for line in page.lines() {
        let Some(rest) = line.strip_prefix("| `--") else { continue };
        let Some(end) = rest.find(['=', '`', '[']) else { continue };
        let long = rest[..end].to_string();
        let short = line
            .split('|')
            .map(str::trim)
            .find_map(|cell| cell.strip_prefix("`-").and_then(|c| c.strip_suffix('`')).filter(|c| c.len() == 1))
            .unwrap_or_default()
            .to_string();
        flags.insert((long, short));
    }
    flags
}

#[test]
fn cli_args_page_lists_every_flag() {
    let documented = documented();
    // Informational flags are in their own table without a value.
    let informational: BTreeSet<&str> = ["version", "help", "check", "format"].into();
    let documented: BTreeSet<(String, String)> =
        documented.into_iter().filter(|(long, _)| !informational.contains(long.as_str())).collect();
    let parsed: BTreeSet<(String, String)> = CommandLineArgument::get_command_line_arg_list()
        .into_iter()
        .map(|f| (f.long_form, f.short_form))
        .collect();
    let missing: Vec<_> = parsed.difference(&documented).collect();
    let extra: Vec<_> = documented.difference(&parsed).collect();
    assert!(missing.is_empty(), "flags the parser accepts but {PAGE} doesn't list (long, short): {missing:?}");
    assert!(extra.is_empty(), "flags {PAGE} lists that the parser doesn't accept (long, short): {extra:?}");
}
