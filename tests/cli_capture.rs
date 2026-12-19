use std::process::Command;

#[test]
fn invalid_history_days_exit_before_fetching() {
    for args in [
        vec!["--history", "--days"],
        vec!["--history", "--days", "1.5"],
        vec!["--history", "--days=-2"],
        vec!["--days=30"],
    ] {
        let result = Command::new(env!("CARGO_BIN_EXE_hoversage"))
            .args(args)
            .output()
            .unwrap();
        assert_eq!(result.status.code(), Some(1));
        assert!(result.stdout.is_empty());
        assert!(String::from_utf8(result.stderr).unwrap().contains("--days"));
    }
}

#[test]
fn captures_version_and_watch_errors_on_independent_pipes() {
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_hoversage"))
            .args(args)
            .output()
            .unwrap()
    };
    let version = run(&["--version"]);
    assert!(version.status.success());
    assert_eq!(
        String::from_utf8(version.stdout).unwrap().trim(),
        concat!("hoversage ", env!("CARGO_PKG_VERSION"))
    );
    assert!(version.stderr.is_empty());
    for arg in ["--watch=abc", "--watch=0"] {
        let invalid = run(&[arg]);
        assert_eq!(invalid.status.code(), Some(1));
        assert!(invalid.stdout.is_empty());
        assert!(String::from_utf8(invalid.stderr)
            .unwrap()
            .contains("Invalid --watch interval"));
    }
}
