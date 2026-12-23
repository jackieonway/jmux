use std::process::Command;

#[test]
fn local_commands_use_isolated_configuration() {
    let home = std::env::temp_dir().join(format!("jmux-cli-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir(&home).unwrap();
    let run = |args: &[&str], expected| {
        let out = Command::new(env!("CARGO_BIN_EXE_jmux"))
            .env_clear()
            .env("HOME", &home)
            .env("PATH", std::env::var_os("PATH").unwrap())
            .args(args)
            .output()
            .unwrap();
        assert_eq!(
            out.status.code(),
            Some(expected),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8(out.stdout).unwrap()
    };
    assert!(run(&["help"], 0).contains("diagnostics"));
    assert_eq!(run(&["version"], 0).trim(), env!("CARGO_PKG_VERSION"));
    assert_eq!(run(&["-v"], 0), run(&["--version"], 0));
    run(&["pair"], 1);
    run(&["unknown"], 1);
    run(
        &[
            "setup",
            "--origin=https://test.example.com",
            "--rp-id",
            "test.example.com",
            "-p",
            "3111",
            "--no-service",
        ],
        0,
    );
    assert!(run(&["pair"], 0).contains("https://test.example.com/#/pair?code="));
    assert!(run(&["info"], 0).contains(":3111"));
    assert_eq!(run(&["status"], 0), run(&["info"], 0));
    run(&["doctor"], 0);
    run(&["devices", "list"], 0);
    run(&["devices", "unknown"], 1);
    for action in ["status", "start", "restart", "stop", "logs"] {
        run(&["service", action], 1);
    }
    run(&["update", "--check"], 0);
    let db_path = home.join(".jmux/jmux.db");
    rusqlite::Connection::open(&db_path).unwrap().execute("INSERT INTO viewport_events VALUES(1,unixepoch()*1000,'device','run',1,1,'test','',0,'resize')",[]).unwrap();
    for action in ["summary", "list"] {
        assert!(run(&["diagnostics", action], 0).contains("resize"));
    }
    run(&["diagnostics", "list", "--since", "8d"], 1);
    run(&["diagnostics", "clear"], 1);
    assert!(run(&["diagnostics", "inspect", "1"], 0).contains("resize"));
    run(&["diagnostics", "clear", "-y"], 0);
    run(&["diagnostics", "inspect", "1"], 1);
    run(&["uninstall", "--purge"], 1);
    run(&["uninstall"], 0);
    assert!(db_path.exists());
    run(&["uninstall", "--purge", "--yes"], 0);
    assert!(!db_path.exists());
    std::fs::remove_dir_all(home).unwrap();
}
