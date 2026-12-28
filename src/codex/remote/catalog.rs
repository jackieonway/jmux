//! 仅在本机解析桌面的项目和已保存的连接。手机只持有工作区指纹。
use super::*;
use crate::workspace::windows::{quota_file, read_file};
use std::{
    io::Read,
    path::{Path, PathBuf},
};

const ENV: &str = "JMUX_CODEX_REMOTE_WORKSPACES";
const LIMIT: u64 = 16 * 1024 * 1024;

#[derive(Clone)]
pub(super) struct Host {
    pub hostname: String,
    pub port: u16,
    pub identity: PathBuf,
}

pub(super) struct Workspace {
    pub id: String,
    pub cwd: String,
    pub host: Option<Host>,
    label: String,
    alias: String,
    pub host_key: String,
    pub paths: Vec<String>,
}

impl Workspace {
    pub fn windows(&self) -> bool {
        !self.cwd.starts_with('/')
    }
    pub async fn connect(&self) -> Result<transport::Connection, AppError> {
        let h = self.host.as_ref().ok_or_else(denied)?;
        transport::connect(&h.hostname, h.port, &h.identity, self.windows()).await
    }
    pub fn writable(&self) -> bool {
        self.host.is_some()
            && crate::capabilities::Capability::Task.enabled()
            && std::env::var("JMUX_CODEX_REMOTE_CONTROL")
                .is_ok_and(|raw| allowlist(&raw).is_some_and(|ids| ids.contains(self.id.as_str())))
    }
    pub fn public(&self) -> Value {
        let writable = self.writable();
        json!({"id":self.id,"host":self.alias,"hostKey":self.host_key,"platform":if self.windows(){"windows"}else{"linux"},"path":writable.then_some(&self.cwd),"label":self.label,"available":self.host.is_some(),"conversation":true,"archiveRead":true,"writable":writable})
    }
}

fn name<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v[key]
        .as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
}

fn target(v: &Value) -> Option<Host> {
    if v["source"] != "codex-managed" {
        return None;
    }
    let hostname = name(v, "hostname")?;
    let (user, host) = hostname.split_once('@')?;
    if [user, host].iter().any(|s| {
        s.is_empty()
            || s.starts_with('-')
            || !s
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    }) {
        return None;
    }
    let port = u16::try_from(v["sshPort"].as_u64()?)
        .ok()
        .filter(|n| *n != 0)?;
    let key = name(v, "identity")?;
    // 排除 UNC、设备名、替换标记和相对组件，密钥由系统 SSH 读取。
    let bytes = key.as_bytes();
    if bytes.len() < 4
        || !bytes[0].is_ascii_alphabetic()
        || &bytes[1..3] != b":\\"
        || key[3..].contains([':', '/', '%', '$', '"', '*', '?', '<', '>', '|'])
        || key[3..]
            .split('\\')
            .any(|p| p.is_empty() || p.ends_with(['.', ' ']))
    {
        return None;
    }
    Some(Host {
        hostname: hostname.into(),
        port,
        identity: key.into(),
    })
}

// 只使用桌面提供的简短显示名。地址、重复名称和未知连接沿用原来的主机代号。
fn host_label(hosts: &[Value], id: &str) -> String {
    let label = hosts.iter().find(|v| v["hostId"] == id).and_then(|v| {
        let label = name(v, "displayName")?.trim();
        let (_, address) = name(v, "hostname")?.split_once('@')?;
        (label.chars().count() <= 40
            && label
                .chars()
                .all(|c| c.is_alphanumeric() || " -_".contains(c))
            && !label.eq_ignore_ascii_case(address)
            && hosts
                .iter()
                .filter(|h| {
                    name(h, "displayName").is_some_and(|s| s.trim().eq_ignore_ascii_case(label))
                })
                .count()
                == 1)
            .then(|| label.to_owned())
    });
    label.unwrap_or_else(|| format!("SSH · {}", &digest(json!(id))[..6]))
}

fn projects(data: &Value) -> Option<Vec<Workspace>> {
    let hosts = data["codex-managed-remote-connections"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let projects = data["remote-projects"].as_array()?;
    if projects.len() > 1024 || hosts.len() > 128 {
        return None;
    }
    let mut seen = HashSet::new();
    Some(
        projects
            .iter()
            .filter_map(|p| {
                let id = name(p, "hostId")?;
                let cwd = p["remotePath"].as_str()?;
                if !folders::valid_path(cwd) || !seen.insert((id, cwd)) {
                    return None;
                }
                let mut matches = hosts.iter().filter(|h| h["hostId"] == id);
                let host = matches
                    .next()
                    .and_then(target)
                    .filter(|_| matches.next().is_none());
                let target = host
                    .as_ref()
                    .map(|h| json!([h.hostname, h.port, h.identity]));
                let label = name(p, "label").unwrap_or(cwd.rsplit(['/', '\\']).next()?);
                #[cfg(test)]
                let test_workspace = std::env::var("JMUX_WORKSPACE_HOME").ok().filter(|_| {
                    cwd == "/fixture" && std::env::var_os("JMUX_REMOTE_TEST_PROXY").is_some()
                });
                #[cfg(test)]
                let cwd = test_workspace.as_deref().unwrap_or(cwd);
                Some(Workspace {
                    id: digest(json!(["workspace", id, cwd, target])),
                    alias: host_label(hosts, id),
                    host_key: digest(json!(["host", id, target])),
                    cwd: cwd.into(),
                    paths: vec![cwd.into()],
                    label: label.chars().take(120).collect(),
                    host,
                })
            })
            .collect(),
    )
}

// 桌面端迁移后 JSON 文件可能长期保留旧项目。存在 SQLite 时只信任当前配置。
fn sqlite_projects(home: &Path, path: &Path) -> Option<Vec<Workspace>> {
    use rusqlite::{Connection, OpenFlags};
    let mut pins = Vec::new();
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let source = home.join(format!(".codex-global-state.sqlite{suffix}"));
        if !suffix.is_empty() && !source.try_exists().ok()? {
            continue;
        }
        let file = read_file(&source, Some(".codex"))?;
        if !quota_file(&file, &source) {
            return None;
        }
        pins.push(file);
    }
    let db = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY
            | OpenFlags::SQLITE_OPEN_NOFOLLOW
            | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()?;
    db.busy_timeout(Duration::from_millis(150)).ok()?;
    db.execute_batch("PRAGMA query_only=ON; PRAGMA trusted_schema=OFF;")
        .ok()?;
    let mut stmt=db.prepare("SELECT key,value FROM settings WHERE scope='global' AND key IN ('remote-projects','codex-managed-remote-connections') AND length(value)<=?1").ok()?;
    let mut rows = stmt.query([LIMIT]).ok()?;
    let mut data = json!({});
    while let Some(row) = rows.next().ok()? {
        let key: String = row.get(0).ok()?;
        let value: String = row.get(1).ok()?;
        data[key] = serde_json::from_str(&value).ok()?;
    }
    projects(&data)
}

pub(super) fn load(home: &Path) -> Option<Vec<Workspace>> {
    let mut found = desktop(home)?;
    append_extra(&mut found)?;
    Some(found)
}
fn append_extra(found: &mut Vec<Workspace>) -> Option<()> {
    if let Ok(raw) = std::env::var("JMUX_CODEX_REMOTE_ROOTS") {
        apply_extra(found, serde_json::from_str(&raw).ok()?, false)?;
    }
    Some(())
}

// 保存时检查来源，运行时跳过 Codex 已移除的项目。额外根仍需独立授权。
fn apply_extra(found: &mut Vec<Workspace>, roots: Vec<Value>, strict: bool) -> Option<()> {
    for entry in roots {
        let path = entry["path"].as_str()?;
        let Some(source) = found
            .iter()
            .find(|p| entry["workspaceId"] == p.id && p.host.is_some())
        else {
            if strict {
                return None;
            }
            continue;
        };
        if !folders::valid_path(path) || source.windows() == path.starts_with('/') {
            return None;
        }
        if found
            .iter()
            .any(|p| p.host_key == source.host_key && p.cwd == path)
        {
            continue;
        }
        found.push(Workspace {
            id: digest(json!(["extra", source.id, path])),
            cwd: path.into(),
            paths: vec![path.into()],
            host: source.host.clone(),
            label: path.into(),
            alias: source.alias.clone(),
            host_key: source.host_key.clone(),
        });
    }
    Some(())
}

#[derive(Clone)]
pub(crate) struct Choice {
    pub id: String,
    pub host: String,
    pub path: String,
    pub available: bool,
    pub extra: bool,
    pub level: usize,
}

/// 桌面设置只读取本地目录清单，绝不触发 SSH 或远端探测。
fn local_projects() -> Option<Vec<Workspace>> {
    let client = super::super::CodexTasks::new();
    desktop(client.socket_path.parent()?.parent()?)
}

pub(crate) fn valid_allowlist(raw: &str) -> bool {
    allowlist(raw).is_some()
}

pub(crate) fn valid_extra_roots(raw: &str) -> bool {
    let Ok(roots) = serde_json::from_str::<Vec<Value>>(raw) else {
        return false;
    };
    roots.is_empty()
        || local_projects().is_some_and(|mut rows| apply_extra(&mut rows, roots, true).is_some())
}

pub(crate) fn choices() -> Option<Vec<Choice>> {
    let mut rows = local_projects()?;
    let count = rows.len();
    append_extra(&mut rows)?;
    let raw = std::env::var("JMUX_CODEX_REMOTE_CONTROL").unwrap_or_default();
    let controls = allowlist(&raw).unwrap_or_default();
    Some(
        rows.into_iter()
            .enumerate()
            .map(|(i, row)| {
                let level = if !readable(&row.id) {
                    0
                } else if controls.contains(row.id.as_str()) {
                    2
                } else {
                    1
                };
                Choice {
                    id: row.id,
                    host: row.alias,
                    path: row.cwd,
                    available: row.host.is_some(),
                    extra: i >= count,
                    level,
                }
            })
            .collect(),
    )
}

fn desktop(home: &Path) -> Option<Vec<Workspace>> {
    let sqlite = home.join(".codex-global-state.sqlite");
    if sqlite.try_exists().ok()? {
        return sqlite_projects(home, &sqlite);
    }
    let path = home.join(".codex-global-state.json");
    let file = read_file(&path, Some(".codex"))?;
    if !quota_file(&file, &path) || file.metadata().ok()?.len() > LIMIT {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > LIMIT {
        return None;
    }
    projects(&serde_json::from_slice(&bytes).ok()?)
}

fn allowlist(input: &str) -> Option<HashSet<&str>> {
    let ids: HashSet<_> = input.split(',').map(str::trim).collect();
    (ids.len() <= 128 && ids.iter().all(|id| valid_id(id))).then_some(ids)
}

pub(super) fn readable(id: &str) -> bool {
    std::env::var(ENV).is_ok_and(|raw| allowlist(&raw).is_some_and(|ids| ids.contains(id)))
}

pub(crate) fn enabled() -> bool {
    std::env::var(ENV).is_ok_and(|s| allowlist(&s).is_some())
}

pub(super) async fn authorized(state: &Arc<AppState>) -> Result<Vec<Workspace>, AppError> {
    let state = state.clone();
    let home = state
        .codex
        .socket_path
        .parent()
        .and_then(Path::parent)
        .ok_or_else(denied)?
        .to_owned();
    tokio::task::spawn_blocking(move || {
        let allowed = std::env::var(ENV).map_err(|_| denied())?;
        let ids = allowlist(&allowed).ok_or_else(denied)?;
        let mut list = load(&home)
            .ok_or_else(|| AppError::new(503, "CODEX_REMOTE_CONFIG", "无法读取桌面远程项目。"))?;
        list.retain(|p| ids.contains(p.id.as_str()));
        for p in &mut list {
            let extra = state
                .db
                .config_values_with_prefix(&format!("remote-dir:{}:", p.id))
                .map_err(|_| denied())?;
            p.paths.extend(
                extra
                    .into_iter()
                    .filter(|path| folders::within(&p.cwd, path)),
            );
        }
        Ok(list)
    })
    .await
    .map_err(|_| denied())?
}

pub(crate) fn list_local() -> i32 {
    let client = super::super::CodexTasks::new();
    let Some(list) = client
        .socket_path
        .parent()
        .and_then(Path::parent)
        .and_then(load)
    else {
        eprintln!("无法读取当前用户的桌面远程项目。");
        return 1;
    };
    for p in list {
        println!(
            "{}\t{}\t{}\t{}\t{}",
            p.id,
            p.alias,
            if p.host.is_some() {
                "已配置"
            } else {
                "缺少连接"
            },
            p.label,
            p.cwd
        );
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn desktop_sqlite_replaces_stale_json() {
        let dir = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        std::fs::create_dir(&dir).unwrap();
        let old = dir.join(".codex-global-state.json");
        std::fs::write(
            old,
            r#"{"remote-projects":[{"hostId":"a","remotePath":"/old"}]}"#,
        )
        .unwrap();
        assert_eq!(load(&dir).unwrap()[0].cwd, "/old");
        let db = rusqlite::Connection::open(dir.join(".codex-global-state.sqlite")).unwrap();
        db.execute_batch("CREATE TABLE settings(scope TEXT,key TEXT,value TEXT);")
            .unwrap();
        db.execute(
            "INSERT INTO settings VALUES ('global','remote-projects',?1)",
            [r#"[{"hostId":"a","remotePath":"/current"}]"#],
        )
        .unwrap();
        assert_eq!(load(&dir).unwrap()[0].cwd, "/current");
        db.execute("UPDATE settings SET value='[]'", []).unwrap();
        assert!(load(&dir).unwrap().is_empty());
        drop(db);
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn settings_validate_extra_roots_without_ssh() {
        assert!(valid_extra_roots("[]"));
        assert!(!valid_extra_roots("{}"));
        let mut rows = projects(&json!({
            "codex-managed-remote-connections":[{"hostId":"h","source":"codex-managed","hostname":"alice@example.org","sshPort":22,"identity":r"C:\Users\test\.ssh\k"}],
            "remote-projects":[{"hostId":"h","remotePath":"/project"}]
        }))
        .unwrap();
        let id = rows[0].id.clone();
        let missing = json!({"workspaceId":"0".repeat(64),"path":"/"});
        assert!(apply_extra(&mut rows, vec![missing.clone()], true).is_none());
        assert!(apply_extra(&mut rows, vec![missing], false).is_some());
        for path in [r"C:\", "/project/../other", "relative"] {
            let entry = json!({"workspaceId":id,"path":path});
            assert!(apply_extra(&mut rows, vec![entry], true).is_none());
        }
        let root = json!({"workspaceId":id,"path":"/"});
        apply_extra(&mut rows, vec![root.clone(), root], true).unwrap();
        assert_eq!(rows.len(), 2);
        assert_eq!(rows[1].cwd, "/");
        assert_ne!(rows[1].id, id);
        assert_eq!(rows[1].host_key, rows[0].host_key);
    }

    #[test]
    fn desktop_label_or_private_alias() {
        let mut h = json!({"hostId":"a","hostname":"alice@server","displayName":"dev-linux"});
        assert_eq!(host_label(&[h.clone()], "a"), "dev-linux");
        assert!(host_label(
            &[h.clone(), json!({"hostId":"b","displayName":"DEV-LINUX"})],
            "a"
        )
        .starts_with("SSH · "));
        for bad in [
            "alice@server",
            "server",
            "192.0.2.1",
            "a.example.org",
            r"D:\private",
            "   ",
        ] {
            h["displayName"] = json!(bad);
            assert!(host_label(&[h.clone()], "a").starts_with("SSH · "));
        }
    }
    #[test]
    fn restrict_projects_and_rebind() {
        let h = json!({"hostId":"h","source":"codex-managed","hostname":"alice@example.org","sshPort":22,"identity":r"C:\Users\test\.ssh\k"});
        let mut data = json!({"codex-managed-remote-connections":[h],"remote-projects":[
            {"hostId":"h","remotePath":"/one/repo","label":"repo"},
            {"hostId":"h","remotePath":"/one/repo"},
            {"hostId":"h2","remotePath":"/one/repo"},
            {"hostId":"h","remotePath":"/one/../secret"}]});
        let list = projects(&data).unwrap();
        assert_eq!(list.len(), 2);
        let first = &list[0];
        assert!(first.host.is_some() && list[1].host.is_none());
        assert_ne!(first.id, list[1].id);
        let info = first.public().to_string();
        for s in ["alice", "example.org", "Users", "/one/", "identity"] {
            assert!(!info.contains(s));
        }
        for s in ["", "*", "abc", &format!("{},*", first.id)] {
            assert!(allowlist(s).is_none());
        }
        let allowed = allowlist(&first.id).unwrap();
        data["codex-managed-remote-connections"][0]["sshPort"] = json!(2222);
        assert!(!allowed.contains(projects(&data).unwrap()[0].id.as_str()));
        for bad in ["-J", "user@-oProxyCommand", "user@host;ls", "user@host\n"] {
            let mut bad_host = h.clone();
            bad_host["hostname"] = json!(bad);
            assert!(target(&bad_host).is_none());
        }
        for path in [r"\\host\share\k", r"C:\foo\..\k", r"D:\a:k", "k"] {
            let mut bad_host = h.clone();
            bad_host["identity"] = json!(path);
            assert!(target(&bad_host).is_none());
        }
    }
}
