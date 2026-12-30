//! Read-only Git inspection for a server-verified thread directory.
use std::{process::Stdio, time::Duration};

use serde_json::{json, Value};
use tokio::{io::AsyncReadExt, process::Command, sync::Semaphore};

use crate::errors::AppError;

const MAX_OUTPUT: usize = 512 * 1024;
const MAX_FILES: usize = 250;
const MAX_PATCH_LINES: usize = 2500;
const FLAGS: &[&str] = &[
    "--no-pager",
    "--no-optional-locks",
    "-c",
    "core.fsmonitor=false",
    "-c",
    "protocol.allow=never",
];
pub(super) const ENV: &[(&str, &str)] = &[
    ("GIT_TERMINAL_PROMPT", "0"),
    ("GIT_NO_LAZY_FETCH", "1"),
    ("LC_ALL", "C"),
];

fn unavailable() -> AppError {
    AppError::new(
        503,
        "GIT_UNAVAILABLE",
        "Git changes are unavailable for this workspace.",
    )
}

pub(super) fn local(args: &[String]) -> Result<Command, AppError> {
    let mut cmd = Command::new("git");
    for (key, _) in std::env::vars_os() {
        if key
            .to_string_lossy()
            .to_ascii_uppercase()
            .starts_with("GIT_")
        {
            cmd.env_remove(key);
        }
    }
    cmd.envs(ENV.iter().copied()).args(args);
    #[cfg(windows)]
    cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    Ok(cmd)
}

async fn output(mut cmd: Command) -> Result<(Option<i32>, Vec<u8>, bool), AppError> {
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .kill_on_drop(true)
        .spawn()
        .map_err(|_| unavailable())?;
    let stdout = child.stdout.take().ok_or_else(unavailable)?;
    let mut bytes = Vec::new();
    stdout
        .take((MAX_OUTPUT + 1) as u64)
        .read_to_end(&mut bytes)
        .await
        .map_err(|_| unavailable())?;
    if bytes.len() > MAX_OUTPUT {
        bytes.truncate(MAX_OUTPUT);
        return Ok((Some(0), bytes, true));
    }
    let status = child.wait().await.map_err(|_| unavailable())?;
    Ok((status.code(), bytes, false))
}

fn path_ok(path: &str) -> bool {
    path.len() <= 4096
        && !path.is_empty()
        && !path.chars().any(char::is_control)
        && !path.contains(['\\', ':'])
        && path.split('/').all(|part| {
            let lower = part.to_ascii_lowercase();
            crate::workspace::allowed(&lower)
                && !matches!(lower.as_str(), ".git" | ".npmrc" | ".netrc")
                && !lower.starts_with(".env.")
                && !lower.starts_with(".jmux-upload-")
        })
}

fn diff_args(cached: bool, stat: bool) -> Vec<&'static str> {
    let mut args = vec![
        "diff",
        "--relative",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
        "--no-renames",
        "--ignore-submodules=all",
    ];
    if cached {
        args.push("--cached");
    }
    if stat {
        args.extend(["--numstat", "-z"]);
    } else {
        args.push("--patch");
    }
    args.push("--");
    args
}

fn counts<'a>(bytes: &'a [u8], scope: &'static str) -> impl Iterator<Item = Value> + 'a {
    bytes.split_inclusive(|b| *b == 0).filter_map(move |line| {
        let line = std::str::from_utf8(line.strip_suffix(&[0])?).ok()?;
        let mut fields = line.splitn(3, '\t');
        let added = fields.next()?.parse::<u64>().ok();
        let removed = fields.next()?.parse::<u64>().ok();
        let path = fields.next().filter(|p| path_ok(p))?;
        Some(json!({"path":path,"scope":scope,"added":added,"removed":removed}))
    })
}

// Fixed Git operations only. The directory comes from the bound thread and the
// optional path is a literal, relative pathspec restricted to that directory.
pub(super) async fn inspect(
    cwd: &str,
    query: &Value,
    command: impl Fn(&[String]) -> Result<Command, AppError>,
) -> Result<Value, AppError> {
    static READERS: Semaphore = Semaphore::const_new(4);
    let _slot = READERS
        .try_acquire()
        .map_err(|_| AppError::new(429, "GIT_BUSY", "Try again shortly."))?;
    tokio::time::timeout(Duration::from_secs(12), async {
        let base: Vec<String> = FLAGS
            .iter()
            .copied()
            .chain(["-C", cwd])
            .map(str::to_owned)
            .collect();
        let run = |overrides: &[String], args: &[&str]| {
            let argv: Vec<_> = base
                .iter()
                .cloned()
                .chain(overrides.iter().cloned())
                .chain(args.iter().map(|s| (*s).to_owned()))
                .collect();
            let cmd = command(&argv);
            async move { output(cmd?).await }
        };
        let (status, root, cut) =
            run(&[], &["rev-parse", "--show-toplevel", "--show-prefix"]).await?;
        if status == Some(128) {
            return Ok(json!({"repository":false}));
        }
        if status != Some(0) || cut || !same_work_directory(&root, cwd) {
            return Err(unavailable());
        }

        // A Git diff can otherwise run configured clean/process filters over
        // the working copy. Neutralize those drivers as well as diff helpers.
        let (status, config, truncated) = run(
            &[],
            &[
                "config",
                "--includes",
                "--null",
                "--name-only",
                "--get-regexp",
                r"^filter\..*\.(clean|process|required)$",
            ],
        )
        .await?;
        if truncated || !matches!(status, Some(0 | 1)) {
            return Err(unavailable());
        }
        let mut overrides = Vec::new();
        for key in config.split(|b| *b == 0).filter(|key| !key.is_empty()) {
            let key = std::str::from_utf8(key).map_err(|_| unavailable())?;
            if key.contains('=') || key.chars().any(char::is_control) || overrides.len() >= 128 {
                return Err(unavailable());
            }
            let value = if key.ends_with(".required") {
                "false"
            } else {
                ""
            };
            overrides.extend(["-c".to_owned(), format!("{key}={value}")]);
        }

        if let Some(path) = query.get("path") {
            let path = path
                .as_str()
                .filter(|p| path_ok(p))
                .ok_or_else(super::actions::invalid)?;
            let cached = match query["scope"].as_str() {
                Some("staged") => true,
                Some("unstaged") => false,
                _ => return Err(super::actions::invalid()),
            };
            let literal = format!(":(literal)./{path}");
            let descendants = format!(":(exclude,literal)./{path}/");
            let mut args = diff_args(cached, false);
            args.extend([literal.as_str(), descendants.as_str()]);
            let (status, patch, truncated) = run(&overrides, &args).await?;
            if status != Some(0) {
                return Err(unavailable());
            }
            let mut lines = patch.split_inclusive(|byte| *byte == b'\n');
            let end = lines.by_ref().take(MAX_PATCH_LINES).map(<[u8]>::len).sum();
            return Ok(json!({"patch":String::from_utf8_lossy(&patch[..end]),"truncated":truncated || lines.next().is_some()}));
        }

        let (status, branch, _) = run(&[], &["symbolic-ref", "--quiet", "--short", "HEAD"]).await?;
        let branch = (status == Some(0))
            .then(|| trim(&branch))
            .filter(|s| !s.is_empty());
        let stat = |cached| {
            let mut args = diff_args(cached, true);
            args.push(".");
            run(&overrides, &args)
        };
        let ((staged_status, staged, staged_cut), (dirty_status, dirty, dirty_cut)) =
            tokio::try_join!(stat(true), stat(false))?;
        let (new_status, untracked, new_cut) = run(
            &[],
            &[
                "ls-files",
                "--others",
                "--exclude-standard",
                "-z",
                "--",
                ".",
            ],
        )
        .await?;
        if [staged_status, dirty_status, new_status]
            .iter()
            .any(|s| *s != Some(0))
        {
            return Err(unavailable());
        }
        let new_files = untracked.split_inclusive(|b| *b == 0).filter_map(|row| {
            let path = std::str::from_utf8(row.strip_suffix(&[0])?)
                .ok()
                .filter(|p| path_ok(p))?;
            Some(json!({"path":path,"scope":"untracked"}))
        });
        let mut rows = counts(&dirty, "unstaged")
            .chain(counts(&staged, "staged"))
            .chain(new_files);
        let files: Vec<_> = rows.by_ref().take(MAX_FILES).collect();
        let truncated = staged_cut || dirty_cut || new_cut || rows.next().is_some();
        Ok(json!({"repository":true,"branch":branch,"files":files,"truncated":truncated}))
    })
    .await
    .map_err(|_| unavailable())?
}

fn same_work_directory(root: &[u8], cwd: &str) -> bool {
    let Some((top, prefix)) = trim(root)
        .split_once('\n')
        .or_else(|| (!trim(root).is_empty()).then_some((trim(root), "")))
    else {
        return false;
    };
    let top = top.trim_end_matches(['\r', '/']);
    let full = if prefix.is_empty() {
        top.to_owned()
    } else {
        format!("{top}/{}", prefix.trim_end_matches('/'))
    };
    if cwd.starts_with('/') {
        full == cwd.trim_end_matches('/')
    } else {
        full.eq_ignore_ascii_case(cwd.replace('\\', "/").trim_end_matches('/'))
    }
}

fn trim(bytes: &[u8]) -> &str {
    std::str::from_utf8(bytes)
        .unwrap_or_default()
        .trim_end_matches(['\r', '\n'])
}

#[cfg(all(test, target_os = "linux"))]
#[tokio::test]
async fn reads_only_the_current_directory_and_requested_file() {
    use std::{fs, path::PathBuf};

    struct Fixture(PathBuf);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    let root = Fixture(std::env::temp_dir().join(format!("jmux-git-{}", uuid::Uuid::new_v4())));
    let repo = &root.0;
    let sub = repo.join("sub");
    fs::create_dir_all(sub.join("nested")).unwrap();
    let git = |args: &[&str]| {
        assert!(
            std::process::Command::new("git")
                .current_dir(repo)
                .args(args)
                .output()
                .unwrap()
                .status
                .success(),
            "{args:?}"
        );
    };
    git(&["init", "-q", "-b", "fixture"]);
    for path in [
        "outside.txt",
        "sub/file with spaces.txt",
        "sub/nested/child.txt",
        "sub/.env",
    ] {
        fs::write(repo.join(path), "before\n").unwrap();
    }
    git(&["add", "."]);
    git(&[
        "-c",
        "user.name=JMux",
        "-c",
        "user.email=jmux@example.test",
        "commit",
        "-qm",
        "fixture",
    ]);
    fs::write(sub.join("file with spaces.txt"), "staged\n").unwrap();
    git(&["add", "sub/file with spaces.txt"]);
    for path in [
        "outside.txt",
        "sub/file with spaces.txt",
        "sub/nested/child.txt",
        "sub/.env",
        "sub/new.txt",
    ] {
        fs::write(repo.join(path), "pending\n").unwrap();
    }
    fs::write(sub.join(".gitattributes"), "*.txt filter=fixture\n").unwrap();
    git(&["config", "filter.fixture.clean", "touch FILTER_RAN; cat"]);
    git(&["config", "filter.fixture.required", "true"]);

    let cwd = sub.to_str().unwrap();
    let view = inspect(cwd, &json!({}), local).await.unwrap();
    assert_eq!(view["branch"], "fixture");
    let paths: Vec<_> = view["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|file| {
            (
                file["scope"].as_str().unwrap(),
                file["path"].as_str().unwrap(),
            )
        })
        .collect();
    assert!(paths.contains(&("unstaged", "file with spaces.txt")));
    assert!(paths.contains(&("staged", "file with spaces.txt")));
    assert!(paths.contains(&("untracked", "new.txt")));
    assert!(!paths
        .iter()
        .any(|(_, path)| matches!(*path, "outside.txt" | ".env")));

    let patch = inspect(
        cwd,
        &json!({"scope":"unstaged","path":"file with spaces.txt"}),
        local,
    )
    .await
    .unwrap();
    assert!(patch["patch"].as_str().unwrap().contains("+pending"));
    assert!(!repo.join("FILTER_RAN").exists());
    let directory = inspect(cwd, &json!({"scope":"unstaged","path":"nested"}), local)
        .await
        .unwrap();
    assert_eq!(directory["patch"], "");
    for path in ["../outside.txt", ".env", "C:/outside.txt"] {
        assert!(
            inspect(cwd, &json!({"scope":"unstaged","path":path}), local)
                .await
                .is_err()
        );
    }
}
