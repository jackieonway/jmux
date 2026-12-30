//! 仅在本机解析桌面的项目和已保存的连接。手机只持有工作区指纹。
use super::*;
use crate::windows_tray::automatic_projects;
use crate::workspace::windows::{quota_file, read_file};
use std::{
    io::Read,
    path::{Path, PathBuf},
};

const ENV: &str = "JMUX_CODEX_REMOTE_WORKSPACES";
const LIMIT: u64 = 16 * 1024 * 1024;

#[derive(Clone)]
pub(super) enum Host {
    Ssh {
        hostname: String,
        port: u16,
        identity: PathBuf,
    },
    Wsl {
        guid: String,
        uid: u32,
    },
}

impl Host {
    fn fingerprint(&self) -> Value {
        match self {
            Self::Ssh {
                hostname,
                port,
                identity,
            } => json!([hostname, port, identity]),
            Self::Wsl { guid, uid } => json!(["wsl", guid, uid]),
        }
    }

    pub(super) fn pin(&self) -> Result<Option<std::fs::File>, AppError> {
        match self {
            Self::Ssh { identity, .. } => transport::pin_identity(identity).map(Some),
            Self::Wsl { .. } => Ok(None),
        }
    }
}

pub(super) struct Workspace {
    pub id: String,
    pub cwd: String,
    pub host: Option<Host>,
    pub wsl: Option<wsl::Origin>,
    pub desktop_project_id: Option<String>,
    pub(super) label: String,
    pub(super) alias: String,
    pub host_key: String,
    pub paths: Vec<String>,
    pub account: bool,
    pub desktop_host: Option<String>,
}

impl Workspace {
    pub fn windows(&self) -> bool {
        !self.cwd.is_empty() && !self.cwd.starts_with('/')
    }
    pub async fn connect(&self) -> Result<transport::Connection, AppError> {
        if self.is_unc() {
            return transport::connect_windows().await;
        }
        let h = self.host.as_ref().ok_or_else(denied)?;
        let platform = (!self.cwd.is_empty()).then_some(self.windows());
        match h {
            Host::Ssh {
                hostname,
                port,
                identity,
            } => transport::connect(hostname, *port, identity, platform).await,
            Host::Wsl { guid, .. } => transport::connect_wsl(guid).await,
        }
    }
    pub(super) fn is_unc(&self) -> bool {
        matches!(self.wsl, Some(wsl::Origin::WindowsUnc(_)))
    }
    pub(super) fn direct_thread_lookup(&self) -> bool {
        self.account || self.wsl.is_some()
    }
    pub(super) fn same_directory(&self, left: &str, right: &str) -> bool {
        left == right || (self.is_unc() && wsl::same_unc_path(left, right))
    }
    pub(super) fn project_root(&self, path: &str) -> Option<String> {
        if let Some(origin) = &self.wsl {
            return self
                .paths
                .iter()
                .filter_map(|root| {
                    origin
                        .match_depth(std::slice::from_ref(root), path)
                        .map(|depth| (depth, origin.launch_path(root)))
                })
                .max_by_key(|(depth, _)| *depth)
                .map(|(_, root)| root);
        }
        if self.account {
            folders::root(path).map(str::to_owned)
        } else {
            Some(self.cwd.clone())
        }
    }
    pub fn contains(&self, path: &str) -> bool {
        if let Some(origin) = &self.wsl {
            return origin.match_depth(&self.paths, path).is_some();
        }
        if self.account {
            folders::valid_path(path)
                && (self.cwd.is_empty() || self.windows() != path.starts_with('/'))
        } else {
            folders::within(&self.cwd, path)
        }
    }
    pub fn readable(&self) -> bool {
        if self.account || self.wsl.is_some() {
            automatic_projects()
        } else {
            readable(&self.id)
        }
    }
    pub fn writable(&self) -> bool {
        if !crate::capabilities::Capability::Task.enabled() {
            return false;
        }
        if self.wsl.is_some() {
            return automatic_projects();
        }
        self.host.is_some()
            && if self.account {
                automatic_projects()
            } else {
                std::env::var("JMUX_CODEX_REMOTE_CONTROL").is_ok_and(|raw| {
                    allowlist(&raw).is_some_and(|ids| ids.contains(self.id.as_str()))
                })
            }
    }
    pub fn public(&self) -> Value {
        let writable = self.writable();
        let kind = match &self.wsl {
            Some(wsl::Origin::Native(_)) => "wsl",
            Some(wsl::Origin::WindowsUnc(_)) => "wsl-unc",
            None if matches!(self.host, Some(Host::Wsl { .. })) => "wsl",
            None => "ssh",
        };
        let project_roots = self.wsl.as_ref().map(|origin| {
            self.paths
                .iter()
                .map(|path| origin.launch_path(path))
                .collect::<Vec<_>>()
        });
        json!({"id":self.id,"kind":kind,"projectRoots":project_roots,"host":self.alias,"hostKey":self.host_key,"account":self.account,"platform":if self.cwd.is_empty(){"unknown"}else if self.windows(){"windows"}else{"linux"},"path":(writable && !self.cwd.is_empty()).then_some(&self.cwd),"label":self.label,"available":self.host.is_some() || self.wsl.is_some(),"showEmpty":self.wsl.is_some(),"desktopProjectId":self.desktop_project_id,"conversation":true,"archiveRead":true,"archiveWrite":self.account && writable,"writable":writable})
    }
}

pub(super) fn name<'a>(v: &'a Value, key: &str) -> Option<&'a str> {
    v[key]
        .as_str()
        .filter(|s| !s.trim().is_empty() && s.len() <= 512 && !s.chars().any(char::is_control))
}

fn target(v: &Value) -> Option<Host> {
    if v["source"] != "codex-managed" {
        return None;
    }
    let (user, host) = name(v, "hostname")?.split_once('@')?;
    ssh_target(
        user,
        host,
        u16::try_from(v["sshPort"].as_u64()?).ok()?,
        name(v, "identity")?,
    )
}

fn ssh_target(user: &str, host: &str, port: u16, key: &str) -> Option<Host> {
    if [user, host].iter().any(|s| {
        s.is_empty()
            || s.starts_with('-')
            || !s
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._-".contains(&c))
    }) {
        return None;
    }
    // 排除 UNC、设备名、替换标记和相对组件，密钥由系统 SSH 读取。
    let bytes = key.as_bytes();
    if port == 0
        || bytes.len() < 4
        || !bytes[0].is_ascii_alphabetic()
        || &bytes[1..3] != b":\\"
        || key[3..].contains([':', '/', '%', '$', '"', '*', '?', '<', '>', '|'])
        || key[3..]
            .split('\\')
            .any(|p| p.is_empty() || p.ends_with(['.', ' ']) || p.chars().any(char::is_control))
    {
        return None;
    }
    Some(Host::Ssh {
        hostname: format!("{user}@{host}"),
        port,
        identity: key.into(),
    })
}

fn discovered_loopback(host: &Value, id: &str) -> Option<Host> {
    let alias = id.strip_prefix("remote-ssh-discovered:")?;
    if host["source"] != "discovered"
        || host["alias"] != alias
        || !alias.starts_with("wsl-")
        || !wsl::valid_distribution(alias)
    {
        return None;
    }
    let home = crate::config::home_dir();
    let path = home.join(".ssh").join("config");
    let file = read_file(&path, Some(".ssh"))?;
    if !quota_file(&file, &path) {
        return None;
    }
    const MAX_CONFIG: u64 = 64 * 1024;
    let mut config = String::new();
    file.take(MAX_CONFIG + 1).read_to_string(&mut config).ok()?;
    if config.len() as u64 > MAX_CONFIG {
        return None;
    }
    let (user, address, port, identity) = wsl::loopback_ssh_settings(&config, alias)?;
    let key = if let Some(relative) = identity.strip_prefix("~/") {
        home.join(relative)
    } else {
        PathBuf::from(identity)
    };
    ssh_target(user, address, port, &key.to_str()?.replace('/', "\\"))
}

fn loopback_projects(
    hosts: &[Value],
    projects: &[Value],
    native_projects: &[Workspace],
) -> Vec<Workspace> {
    let targets: std::collections::HashMap<_, _> = hosts
        .iter()
        .filter_map(|entry| {
            let id = name(entry, "hostId")?;
            if hosts.iter().filter(|host| host["hostId"] == id).count() != 1
                || native_projects
                    .iter()
                    .any(|p| p.desktop_host.as_deref() == Some(id))
            {
                return None;
            }
            Some((id, discovered_loopback(entry, id)?))
        })
        .collect();
    let mut seen = HashSet::new();
    projects
        .iter()
        .filter_map(|project| {
            let id = name(project, "hostId")?;
            let host = targets.get(id)?;
            let alias = id.strip_prefix("remote-ssh-discovered:")?;
            let path = wsl::linux_root(project["remotePath"].as_str()?)?;
            if !seen.insert((id, path)) {
                return None;
            }
            let label =
                name(project, "label").unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path));
            let mut workspace = wsl::workspace(
                path,
                label,
                wsl::Origin::Native(alias.to_owned()),
                vec![path.to_owned()],
            );
            let identity = host.fingerprint();
            workspace.id = digest(json!([workspace.id, identity]));
            workspace.host_key = digest(json!([workspace.host_key, identity]));
            workspace.desktop_host = Some(id.into());
            workspace.host = Some(host.clone());
            Some(workspace)
        })
        .collect()
}

// 只使用桌面提供的简短显示名。地址、重复名称和未知连接沿用原来的主机代号。
fn host_label(hosts: &[Value], id: &str) -> String {
    if let Some(distro) = id.strip_prefix("remote-wsl:") {
        return format!("WSL · {distro}");
    }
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

// 主机不依赖已固定的项目。保存过的路径只用于选择代理启动命令和初始目录。
#[cfg(test)]
fn accounts(hosts: &[Value], projects: &[Value]) -> Vec<Workspace> {
    accounts_with_wsl(hosts, projects, wsl_hosts(projects))
}

fn accounts_with_wsl(
    hosts: &[Value],
    projects: &[Value],
    mut wsl: std::collections::HashMap<String, Host>,
) -> Vec<Workspace> {
    let ssh = hosts.iter().filter_map(|entry| {
        let id = name(entry, "hostId")?;
        if id.starts_with("remote-wsl:") || hosts.iter().filter(|h| h["hostId"] == id).count() != 1
        {
            return None;
        }
        Some((id, target(entry)?))
    });
    let distributions = projects.iter().filter_map(|p| {
        let id = name(p, "hostId")?;
        p["remotePath"]
            .as_str()
            .filter(|path| path.starts_with('/') && folders::valid_path(path))?;
        Some((id, wsl.remove(id)?))
    });
    ssh.chain(distributions)
        .map(|(id, host)| {
            let host_key = digest(json!(["host", id, host.fingerprint()]));
            let alias = host_label(hosts, id);
            let cwd = projects
                .iter()
                .filter(|p| p["hostId"] == id)
                .filter_map(|p| p["remotePath"].as_str())
                .find(|path| {
                    folders::valid_path(path)
                        && (!matches!(host, Host::Wsl { .. }) || path.starts_with('/'))
                })
                .unwrap_or_default();
            Workspace {
                id: digest(json!(["account", host_key])),
                cwd: cwd.into(),
                paths: Vec::new(),
                account: true,
                desktop_host: Some(id.into()),
                label: alias.clone(),
                alias,
                host_key,
                host: Some(host),
                wsl: None,
                desktop_project_id: None,
            }
        })
        .collect()
}

// 只接入桌面已保存且仍属于当前 Windows 用户的发行版。重装同名发行版会改变 GUID。
fn wsl_hosts(projects: &[Value]) -> std::collections::HashMap<String, Host> {
    use winreg::{enums::HKEY_CURRENT_USER, RegKey};
    let mut result = std::collections::HashMap::new();
    if !projects.iter().any(|p| {
        name(p, "hostId").is_some_and(|s| {
            s.starts_with("remote-wsl:") || s.starts_with("remote-ssh-discovered:wsl-")
        })
    }) {
        return result;
    }
    let Ok(root) = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey(r"Software\Microsoft\Windows\CurrentVersion\Lxss")
    else {
        return result;
    };
    for key in root.enum_keys().flatten() {
        let Ok(guid) = uuid::Uuid::parse_str(&key) else {
            continue;
        };
        let Ok(distro) = root.open_subkey(key) else {
            continue;
        };
        let Ok(distribution) = distro.get_value::<String, _>("DistributionName") else {
            continue;
        };
        let uid = distro.get_value::<u32, _>("DefaultUid").unwrap_or_default();
        result.insert(
            format!("remote-wsl:{distribution}"),
            Host::Wsl {
                guid: guid.braced().to_string(),
                uid,
            },
        );
    }
    result
}

fn projects(data: &Value) -> Option<Vec<Workspace>> {
    let hosts = data["codex-managed-remote-connections"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    if hosts.len() > 128 {
        return None;
    }
    let projects = data["remote-projects"].as_array();
    if automatic_projects() {
        let projects = projects.map_or(&[][..], |p| &p[..p.len().min(1024)]);
        let mut registered = wsl_hosts(projects);
        registered.retain(|host, _| !wsl::native_connection_disabled(data, host));
        let registry = wsl_hosts(projects);
        let native_projects = wsl::projects(hosts, projects, &data["local-projects"], data);
        let mut result = accounts_with_wsl(hosts, projects, registered);
        result.extend(loopback_projects(hosts, projects, &native_projects));
        result.extend(native_projects.into_iter().filter_map(|mut project| {
            if let Some(wsl::Origin::Native(distribution)) = &project.wsl {
                if project
                    .desktop_host
                    .as_deref()
                    .is_some_and(|id| id.starts_with("remote-wsl:"))
                {
                    // Registered native connections use the desktop account view.
                    return None;
                }
                let host = registry.get(&format!("remote-wsl:{distribution}"))?.clone();
                let identity = host.fingerprint();
                project.id = digest(json!([project.id, identity]));
                project.host_key = digest(json!([project.host_key, identity]));
                project.host = Some(host);
            }
            Some(project)
        }));
        return Some(result);
    }
    let projects = projects.filter(|p| p.len() <= 1024)?;
    let mut seen = HashSet::new();
    let wsl = wsl_hosts(projects);
    Some(
        projects
            .iter()
            .filter_map(|p| {
                let id = name(p, "hostId")?;
                let cwd = p["remotePath"].as_str()?;
                if !folders::valid_path(cwd) || !seen.insert((id, cwd)) {
                    return None;
                }
                let host = if id.starts_with("remote-wsl:") {
                    if !cwd.starts_with('/') {
                        return None;
                    }
                    wsl.get(id).cloned()
                } else {
                    let mut matches = hosts.iter().filter(|h| h["hostId"] == id);
                    matches
                        .next()
                        .and_then(target)
                        .filter(|_| matches.next().is_none())
                };
                let target = host.as_ref().map(Host::fingerprint);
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
                    account: false,
                    desktop_host: None,
                    label: label.chars().take(120).collect(),
                    host,
                    wsl: None,
                    desktop_project_id: None,
                })
            })
            .collect(),
    )
}

// 桌面端迁移后 JSON 文件可能长期保留旧项目。存在 SQLite 时只信任当前配置。
fn sqlite_settings(home: &Path, path: &Path, labels: bool) -> Option<Value> {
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
    // 终端输入等授权检查无需读取会话归属表。
    let sql = if labels {
        "SELECT key,value FROM settings WHERE scope='global' AND key IN
        ('local-projects','remote-projects','project-order','thread-project-assignments',
         'thread-project-membership-host-ids','app-server-project-id-by-legacy-project-id-by-host')
        AND length(value)<=?1"
    } else {
        "SELECT key,value FROM settings WHERE scope='global' AND length(value)<=?1
        AND (key IN ('remote-projects','codex-managed-remote-connections') OR (?2 AND
          (key='local-projects' OR key GLOB ?3)))"
    };
    let mut stmt = db.prepare(sql).ok()?;
    let mut rows = if labels {
        stmt.query([LIMIT]).ok()?
    } else {
        stmt.query(rusqlite::params![
            LIMIT,
            automatic_projects(),
            format!("{}*", wsl::CONNECTION_PREFERENCE)
        ])
        .ok()?
    };
    let mut data = json!({});
    while let Some(row) = rows.next().ok()? {
        let key: String = row.get(0).ok()?;
        let value: String = row.get(1).ok()?;
        if matches!(
            key.as_str(),
            "remote-projects" | "codex-managed-remote-connections"
        ) {
            data[key] = serde_json::from_str(&value).ok()?;
        } else if let Ok(value) = serde_json::from_str::<Value>(&value) {
            data[key] = value;
        }
    }
    Some(data)
}

pub(super) fn load(home: &Path) -> Option<Vec<Workspace>> {
    let mut found = projects(&settings(home, false)?)?;
    if automatic_projects() {
        return Some(found);
    }
    // 额外根必须由主机指定来源，再按独立标识授权。桌面已有授权不向上扩展。
    if let Ok(raw) = std::env::var("JMUX_CODEX_REMOTE_ROOTS") {
        let roots: Vec<Value> = serde_json::from_str(&raw).ok()?;
        for entry in roots {
            let path = entry["path"].as_str()?;
            let Some(source) = found
                .iter()
                .find(|p| entry["workspaceId"] == p.id && p.host.is_some())
            else {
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
                account: false,
                desktop_host: None,
                host: source.host.clone(),
                wsl: None,
                desktop_project_id: None,
                label: path.into(),
                alias: source.alias.clone(),
                host_key: source.host_key.clone(),
            });
        }
    }
    Some(found)
}

pub(super) fn settings(home: &Path, labels: bool) -> Option<Value> {
    let sqlite = home.join(".codex-global-state.sqlite");
    if sqlite.try_exists().ok()? {
        return sqlite_settings(home, &sqlite, labels);
    }
    let path = home.join(".codex-global-state.json");
    if automatic_projects() && !path.try_exists().ok()? {
        // 尚未在此账号打开 Codex 桌面。文件存在但无法打开时仍报告配置错误。
        return Some(json!({}));
    }
    let file = read_file(&path, Some(".codex"))?;
    if !quota_file(&file, &path) || file.metadata().ok()?.len() > LIMIT {
        return None;
    }
    let mut bytes = Vec::new();
    file.take(LIMIT + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > LIMIT {
        return None;
    }
    serde_json::from_slice(&bytes).ok()
}

pub(super) fn desktop_project_key(id: &str) -> String {
    digest(json!(["desktop-local-project", id]))
}

fn windows_project_path(path: &str) -> Option<String> {
    let path = path.replace('/', "\\");
    let path = path.strip_prefix(r"\\?\").unwrap_or(&path);
    let root = folders::root(path)?;
    if root == "/" {
        return None;
    }
    let normalized = if path.len() == root.len() {
        path
    } else {
        path.trim_end_matches('\\')
    };
    folders::valid_path(normalized).then(|| normalized.to_lowercase())
}

// The desktop catalogue is authoritative for the Projects view. Directory
// authorization has already run before this metadata is used for grouping.
fn apply_local_project_names(data: &Value, home: &Path, rows: &mut Vec<Value>) {
    let Some(projects) = data["local-projects"].as_object() else {
        return;
    };
    let legacy_ids = data["app-server-project-id-by-legacy-project-id-by-host"]
        .as_object()
        .and_then(|hosts| {
            hosts.iter().find_map(|(key, value)| {
                let path = key.strip_prefix("local:")?;
                path.eq_ignore_ascii_case(home.to_str()?)
                    .then_some(value)
                    .and_then(Value::as_object)
            })
        });
    let roots = projects
        .iter()
        .filter_map(|(id, project)| Some((id.as_str(), project["rootPaths"].as_array()?)))
        .flat_map(|(id, roots)| {
            roots
                .iter()
                .filter_map(move |root| Some((id, windows_project_path(root.as_str()?)?)))
        })
        .collect::<Vec<_>>();
    rows.retain_mut(|row| {
        let Some(thread) = row["id"].as_str() else { return false; };
        let assignment = &data["thread-project-assignments"][thread];
        let membership = &data["thread-project-membership-host-ids"][thread];
        let preferred = (assignment["projectKind"] == "local" && (membership.is_null() || membership == "local"))
            .then_some(assignment["projectId"].as_str())
            .flatten();
        let server = row["projectId"].as_str().map(|id| {
            legacy_ids.and_then(|ids| ids.iter().find_map(|(legacy, current)| (current == id).then_some(legacy.as_str())))
                .unwrap_or(id)
        });
        let by_root = || windows_project_path(row["cwd"].as_str()?).and_then(|cwd| {
            roots.iter().filter(|(_, root)| folders::within(root, &cwd))
                .max_by_key(|(_, root)| root.len()).map(|(id, _)| *id)
        });
        let lookup = |id| Some((id, name(projects.get(id)?, "name")?));
        let Some((id, label)) = preferred.into_iter().chain(server).find_map(lookup)
            .or_else(|| by_root().and_then(lookup)) else { return false; };
        let local_roots = projects[id]["rootPaths"].as_array().into_iter().flatten()
            .filter_map(Value::as_str)
            .filter(|path| windows_project_path(path).is_some() || wsl::unc(path).is_some())
            .map(|path| {
                if windows_project_path(path).is_some() {
                    path.strip_prefix(r"\\?\").unwrap_or(path)
                } else {
                    path
                }
            }).collect::<Vec<_>>();
        row["desktopProject"] = json!({"id":desktop_project_key(id),"name":label.chars().take(120).collect::<String>(),"roots":local_roots});
        true
    });
}

pub(super) fn label_local_tasks(data: &Value, home: &Path, rows: &mut Vec<Value>) {
    if automatic_projects() {
        apply_local_project_names(data, home, rows);
    }
}

fn allowlist(input: &str) -> Option<HashSet<&str>> {
    let ids: HashSet<_> = input.split(',').map(str::trim).collect();
    (ids.len() <= 128 && ids.iter().all(|id| valid_id(id))).then_some(ids)
}

pub(super) fn readable(id: &str) -> bool {
    std::env::var(ENV).is_ok_and(|raw| allowlist(&raw).is_some_and(|ids| ids.contains(id)))
}

pub(crate) fn enabled() -> bool {
    automatic_projects() || std::env::var(ENV).is_ok_and(|s| allowlist(&s).is_some())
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
        let mut list = load(&home)
            .ok_or_else(|| AppError::new(503, "CODEX_REMOTE_CONFIG", "无法读取桌面远程项目。"))?;
        if automatic_projects() {
            return Ok(list);
        }
        let allowed = std::env::var(ENV).map_err(|_| denied())?;
        let ids = allowlist(&allowed).ok_or_else(denied)?;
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
    fn local_desktop_assignment_survives_a_project_root_move() {
        let home = Path::new(r"C:\fixture\.codex");
        let data = json!({
            "local-projects":{
                "legacy":{"name":"二维码生产","rootPaths":[r"\\wsl.localhost\Ubuntu\home\repo"]},
                "keep":{"name":"工具排查","rootPaths":[r"C:\Documents\tools"]}
            },
            "thread-project-assignments":{
                "old-drive":{"projectKind":"local","projectId":"legacy"},
                "other-host":{"projectKind":"remote","projectId":"legacy"}
            },
            "app-server-project-id-by-legacy-project-id-by-host":{
                "local:C:\\fixture\\.codex":{"legacy":"server-project"}
            }
        });
        let mut rows = vec![
            json!({"id":"old-drive","cwd":r"D:\old\repo"}),
            json!({"id":"assigned-by-server","projectId":"server-project"}),
            json!({"id":"other-host","cwd":r"D:\old\repo"}),
            json!({"id":"unassigned","cwd":r"D:\old\repo"}),
            json!({"id":"current-root","cwd":r"\\?\C:\Documents\tools\src"}),
            json!({"id":"adjacent","cwd":r"C:\Documents\tools-old"}),
        ];
        apply_local_project_names(&data, home, &mut rows);
        for row in &rows[..2] {
            assert_eq!(row["desktopProject"]["id"], desktop_project_key("legacy"));
            assert_eq!(row["desktopProject"]["name"], "二维码生产");
        }
        assert_eq!(rows[0]["cwd"], r"D:\old\repo");
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[2]["id"], "current-root");
        assert_eq!(rows[2]["desktopProject"]["name"], "工具排查");
    }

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
    fn account_hosts_do_not_require_pinned_projects() {
        let h = json!({"hostId":"h","source":"codex-managed","hostname":"alice@example.org","sshPort":22,"identity":r"C:\Users\test\.ssh\k"});
        let mut other = h.clone();
        other["hostId"] = json!("other");
        let rows = accounts(
            &[h.clone(), other],
            &[json!({"hostId":"h","remotePath":"/one"})],
        );
        assert_eq!(rows.len(), 2);
        assert_ne!(rows[0].id, rows[1].id);
        assert_eq!(rows[1].public()["platform"], "unknown");
        let params = catalog_params(&rows[0], true);
        assert!(params.get("cwd").is_none());
        assert_eq!(params["archived"], true);
        assert_eq!(params["currentAccountOnly"], true);
        assert_eq!(params["sourceKinds"], json!(crate::codex::THREAD_SOURCES));
        assert!(rows[0].contains("/other/repo"));
        assert!(!rows[0].contains(r"D:\other"));
        assert!(!rows[0].contains("/home/alice/.ssh"));
        assert_eq!(rows[0].id, accounts(std::slice::from_ref(&h), &[])[0].id);
        assert!(accounts(&[h.clone(), h.clone()], &[]).is_empty());
        let mut unmanaged = h;
        unmanaged["source"] = json!("manual");
        assert!(accounts(&[unmanaged], &[]).is_empty());
    }

    #[test]
    fn wsl_saved_projects_share_only_the_registered_distribution() {
        let projects = [
            json!({"hostId":"remote-wsl:Ubuntu","remotePath":"C:\\bad"}),
            json!({"hostId":"remote-wsl:Ubuntu","remotePath":"/work/a"}),
            json!({"hostId":"remote-wsl:Ubuntu","remotePath":"/work/b"}),
            json!({"hostId":"remote-wsl:removed","remotePath":"/work/a"}),
        ];
        let load = |guid: &str| {
            accounts_with_wsl(
                &[],
                &projects,
                [
                    (
                        "remote-wsl:Ubuntu".into(),
                        Host::Wsl {
                            guid: guid.into(),
                            uid: 1000,
                        },
                    ),
                    (
                        "remote-wsl:other".into(),
                        Host::Wsl {
                            guid: "other".into(),
                            uid: 1000,
                        },
                    ),
                ]
                .into(),
            )
        };
        let rows = load("original");
        assert_eq!(rows.len(), 1);
        let ws = &rows[0];
        assert_eq!(ws.public()["host"], "WSL · Ubuntu");
        assert_eq!(ws.public()["platform"], "linux");
        assert_eq!(ws.cwd, "/work/a");
        assert!(!ws.contains(r"C:\work"));
        assert_ne!(ws.id, load("reinstalled")[0].id);
        assert!(!ws.public().to_string().contains("original"));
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
