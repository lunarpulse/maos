use clap::CommandFactory;

/// The long help of `maosctl audit replay`, white space collapsed.
fn help() -> String {
    let mut command = crate::cli::Cli::command();
    let replay = command
        .find_subcommand_mut("audit")
        .and_then(|audit| audit.find_subcommand_mut("replay"))
        .expect("the audit replay command");
    replay
        .render_long_help()
        .to_string()
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

#[test]
fn the_help_lists_exits_0_to_6_and_says_replays_exit_3_is_not_the_verifiers() {
    let help = help();
    for exit in [
        "0 every entry of an evidence bundle verified and replayed",
        "1 a typed failure",
        "2 cannot read or run",
        "3 a JSON audit bundle (any schema but a trajectory's) refused as legacy",
        "4 entries beyond the head refused",
        "5 legacy entries replayed under `--accept-legacy`",
        "6 tail entries replayed under `--accept-tail`",
    ] {
        assert!(help.contains(exit), "the help lists `{exit}`: {help}");
    }
    assert!(
        help.contains(
            "Replay's exit 3 means legacy refused: it is not the standalone verifier's exit 3"
        ),
        "{help}"
    );
    for flag in ["--trust", "--accept-tail", "--accept-legacy"] {
        assert!(help.contains(flag), "{flag}");
    }
    assert!(
        help.contains("only `tools/verify-evidence/verify.py` is independent"),
        "{help}"
    );
}
