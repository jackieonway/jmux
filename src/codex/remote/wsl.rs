//! Desktop WSL projects, scoped to their saved workspace roots.
use super::{catalog, digest, folders};
use serde_json::{json, Value};
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub(super) const CONNECTION_PREFERENCE: &str =
    "electron-account-remote-preference:remote-connection-auto-connect-by-host-id:";

pub(super) fn native_connection_disabled(settings: &Value, host: &str) -> bool {
    let Some(settings) = settings.as_object() else {
        return false;
    };
    let mut signed_in = settings.iter().filter_map(|(key, value)| {
        let account = key.strip_prefix(CONNECTION_PREFERENCE)?;
        if account == "signed-out" {
            return None;
        }
        value[host].as_bool()
    });
    if let Some(enabled) = signed_in.next() {
        // A stale preference from another account must not override an enabled entry.
        return !enabled && signed_in.all(|value| !value);
    }
    settings
        .get(&format!("{CONNECTION_PREFERENCE}signed-out"))
        .is_some_and(|value| value[host] == false)
}

#[derive(Clone)]
pub(super) enum Origin {
    Native(String),
    WindowsUnc(String),
}

impl Origin {
    pub(super) fn launch_path(&self, path: &str) -> String {
        match self {
            Self::Native(_) => path.to_owned(),
            Self::WindowsUnc(distribution) => {
                format!(r"\\wsl.localhost\{distribution}{}", path.replace('/', "\\"))
            }
        }
    }

    pub(super) fn match_depth(&self, roots: &[String], cwd: &str) -> Option<usize> {
        let parsed;
        let path = match self {
            Self::Native(_) => cwd,
            Self::WindowsUnc(distribution) => {
                parsed = unc(cwd)?;
                if !parsed.0.eq_ignore_ascii_case(distribution) {
                    return None;
                }
                &parsed.1
            }
        };
        roots
            .iter()
            .filter(|root| folders::within(root, path))
            .map(String::len)
            .max()
    }
}

pub(super) fn valid_distribution(name: &str) -> bool {
    (1..=80).contains(&name.len())
        && name.as_bytes()[0].is_ascii_alphanumeric()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
}

fn native(id: &str) -> Option<&str> {
    id.strip_prefix("remote-wsl:")
        .filter(|name| valid_distribution(name))
}

fn linux_root(path: &str) -> Option<&str> {
    let path = path.trim_end_matches('/');
    (path.starts_with('/') && folders::valid_path(path)).then_some(path)
}

pub(super) fn unc(path: &str) -> Option<(String, String)> {
    if path.len() > 4096 {
        return None;
    }
    let path = path.replace('\\', "/");
    let rest = path.strip_prefix("//")?;
    let rest = if let Some(device) = rest.strip_prefix("?/") {
        let (form, rest) = device.split_once('/')?;
        if !form.eq_ignore_ascii_case("UNC") {
            return None;
        }
        rest
    } else {
        rest
    };
    let (server, rest) = rest.split_once('/')?;
    if !server.eq_ignore_ascii_case("wsl.localhost") && !server.eq_ignore_ascii_case("wsl$") {
        return None;
    }
    let (distribution, path) = rest.split_once('/')?;
    if !valid_distribution(distribution) {
        return None;
    }
    let path = format!("/{path}");
    Some((distribution.to_owned(), linux_root(&path)?.to_owned()))
}

pub(super) fn unc_volume(path: &str) -> Option<&str> {
    let rest = if let Some(device) = path.strip_prefix(r"\\?\") {
        let (form, rest) = device.split_once('\\')?;
        if !form.eq_ignore_ascii_case("UNC") {
            return None;
        }
        rest
    } else {
        path.strip_prefix(r"\\")?
    };
    let (server, share) = rest.split_once('\\')?;
    if !server.eq_ignore_ascii_case("wsl.localhost") && !server.eq_ignore_ascii_case("wsl$") {
        return None;
    }
    let (distribution, tail) = share.split_once('\\')?;
    valid_distribution(distribution).then(|| &path[..path.len() - tail.len()])
}

pub(super) fn same_unc_path(left: &str, right: &str) -> bool {
    unc(left)
        .zip(unc(right))
        .is_some_and(|((a, path), (b, other))| a.eq_ignore_ascii_case(&b) && path == other)
}

fn workspace(id: &str, name: &str, origin: Origin, paths: Vec<String>) -> catalog::Workspace {
    let (kind, distribution) = match &origin {
        Origin::Native(name) => ("wsl", name),
        Origin::WindowsUnc(name) => ("wsl-unc", name),
    };
    let host_key = digest(json!([kind, distribution.to_ascii_lowercase()]));
    let desktop_project_id =
        matches!(origin, Origin::WindowsUnc(_)).then(|| catalog::desktop_project_key(id));
    let id = digest(json!([host_key, id, paths]));
    let alias = match &origin {
        Origin::Native(_) => format!("WSL · {distribution}"),
        Origin::WindowsUnc(_) => format!("Windows · {distribution}"),
    };
    catalog::Workspace {
        id,
        cwd: origin.launch_path(&paths[0]),
        paths,
        host: None,
        wsl: Some(origin),
        desktop_host: None,
        desktop_project_id,
        account: false,
        host_key,
        label: name.chars().take(120).collect(),
        alias,
    }
}

pub(super) fn projects(
    hosts: &[Value],
    remote: &[Value],
    local: &Value,
    settings: &Value,
) -> Vec<catalog::Workspace> {
    let mut distributions = BTreeSet::new();
    let mut unc_projects = Vec::new();
    if let Some(local) = local.as_object() {
        for (id, project) in local.iter().take(1024) {
            let (Some(name), Some(roots)) = (
                catalog::name(project, "name"),
                project["rootPaths"].as_array(),
            ) else {
                continue;
            };
            let mut groups = BTreeMap::<String, (String, Vec<String>)>::new();
            for (distribution, path) in roots
                .iter()
                .take(64)
                .filter_map(Value::as_str)
                .filter_map(unc)
            {
                let (_, paths) = groups
                    .entry(distribution.to_ascii_lowercase())
                    .or_insert_with(|| (distribution.clone(), Vec::new()));
                if !paths.contains(&path) {
                    paths.push(path);
                }
                distributions.insert(distribution);
            }
            for (distribution, paths) in groups.into_values() {
                unc_projects.push(workspace(id, name, Origin::WindowsUnc(distribution), paths));
            }
        }
    }
    distributions.extend(
        remote
            .iter()
            .filter_map(|p| native(p["hostId"].as_str()?).map(str::to_owned)),
    );

    // Coalesce only an exact desktop WSL alias for one saved distribution.
    let mut aliases = HashMap::<String, Option<&str>>::new();
    for distribution in &distributions {
        let alias = format!(
            "wsl-{}",
            distribution.to_ascii_lowercase().replace('.', "-")
        );
        aliases
            .entry(alias)
            .and_modify(|old| {
                if old.is_some_and(|name| !name.eq_ignore_ascii_case(distribution)) {
                    *old = None;
                }
            })
            .or_insert(Some(distribution.as_str()));
    }
    let discovered: HashMap<_, _> = hosts
        .iter()
        .filter_map(|host| {
            let id = catalog::name(host, "hostId")?;
            let alias = id.strip_prefix("remote-ssh-discovered:")?;
            if host["source"] != "discovered" || catalog::name(host, "displayName") != Some(alias) {
                return None;
            }
            Some((id, aliases.get(alias).copied().flatten()?))
        })
        .collect();
    let mut result = Vec::new();
    let mut seen = HashSet::new();
    // Prefer the discovered connection's label if both records name the same WSL root.
    for project in remote
        .iter()
        .filter(|p| {
            p["hostId"]
                .as_str()
                .is_some_and(|id| discovered.contains_key(id))
        })
        .chain(remote.iter().filter(|p| {
            p["hostId"].as_str().is_some_and(|host| {
                native(host).is_some() && !native_connection_disabled(settings, host)
            })
        }))
    {
        let id = project["hostId"].as_str().unwrap_or_default();
        let Some(distribution) = discovered.get(id).copied().or_else(|| native(id)) else {
            continue;
        };
        let Some(path) = project["remotePath"].as_str().and_then(linux_root) else {
            continue;
        };
        if !seen.insert((distribution.to_ascii_lowercase(), path)) {
            continue;
        }
        let label = catalog::name(project, "label")
            .unwrap_or_else(|| path.rsplit('/').next().unwrap_or(path));
        let mut target = workspace(
            path,
            label,
            Origin::Native(distribution.to_owned()),
            vec![path.to_owned()],
        );
        target.desktop_host = Some(id.to_owned());
        result.push(target);
    }
    result.extend(unc_projects);
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_wsl_unc_paths_can_match_a_saved_root() {
        let origin = Origin::WindowsUnc("Ubuntu-24.04".into());
        let roots = ["/home/user/Repo".to_owned()];
        for path in [
            r"\\wsl.localhost\Ubuntu-24.04\home\user\Repo",
            r"\\?\UNC\wsl$\ubuntu-24.04\home\user\Repo\src",
            "//wsl.localhost/Ubuntu-24.04/home/user/Repo/src",
        ] {
            assert_eq!(origin.match_depth(&roots, path), Some(roots[0].len()));
        }
        for path in [
            r"\\other\Ubuntu-24.04\home\user\Repo",
            r"\\wsl.localhost\Other\home\user\Repo",
            r"\\wsl$\Ubuntu-24.04\home\user\repo",
            r"\\wsl$\Ubuntu-24.04\home\user\RepoElsewhere",
            r"\\wsl$\Ubuntu-24.04\home\user\Repo\..\private",
            r"C:\home\user\Repo",
            "/home/user/Repo",
        ] {
            assert_eq!(origin.match_depth(&roots, path), None, "{path}");
        }
        assert_eq!(
            unc_volume(r"\\wsl.localhost\Ubuntu-24.04\home\repo"),
            Some(r"\\wsl.localhost\Ubuntu-24.04\")
        );
        assert!(same_unc_path(
            r"\\wsl.localhost\Ubuntu-24.04\home\repo",
            r"\\?\UNC\wsl$\ubuntu-24.04\home\repo"
        ));
        assert!(!same_unc_path(
            r"\\wsl.localhost\Ubuntu-24.04\home\repo",
            r"\\wsl.localhost\Ubuntu-24.04\home\Repo"
        ));
        assert!(!valid_distribution("--user"));
        assert!(!valid_distribution("Ubuntu;whoami"));
    }

    #[test]
    fn disabled_native_wsl_does_not_hide_the_discovered_alias_or_unc_project() {
        let native_host = "remote-wsl:Ubuntu-24.04";
        let discovered_host = "remote-ssh-discovered:wsl-ubuntu-24-04";
        let settings = json!({
            (format!("{CONNECTION_PREFERENCE}fixture")): {(native_host):false,(discovered_host):true},
            (format!("{CONNECTION_PREFERENCE}signed-out")): {(native_host):true},
        });
        let hosts = [
            json!({"hostId":discovered_host,"displayName":"wsl-ubuntu-24-04","source":"discovered"}),
        ];
        let remote = [
            json!({"hostId":native_host,"remotePath":"/home/bi","label":"bi"}),
            json!({"hostId":discovered_host,"remotePath":"/home/other","label":"SSH project"}),
        ];
        let local = json!({"desk":{"name":"Windows project","rootPaths":[r"\\wsl.localhost\Ubuntu-24.04\home\bi"]}});
        let found = projects(&hosts, &remote, &local, &settings);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].public()["label"], "SSH project");
        assert_eq!(found[1].public()["label"], "Windows project");

        let legacy = json!({(format!("{CONNECTION_PREFERENCE}signed-out")): {(native_host):false}});
        assert!(native_connection_disabled(&legacy, native_host));
        assert!(!native_connection_disabled(&Value::Null, native_host));
    }

    #[test]
    fn desktop_project_names_and_multi_root_unc_survive_discovery() {
        let hosts = [json!({
            "hostId":"remote-ssh-discovered:wsl-ubuntu-24-04",
            "displayName":"wsl-ubuntu-24-04",
            "source":"discovered"
        })];
        let remote = [
            json!({"hostId":"remote-wsl:Ubuntu-24.04","remotePath":"/home/repo","label":"旧项目名"}),
            json!({"hostId":"remote-ssh-discovered:wsl-ubuntu-24-04","remotePath":"/home/repo","label":"当前备注"}),
            json!({"hostId":"remote-ssh-discovered:unrelated","remotePath":"/home/other","label":"其他主机"}),
        ];
        let local = json!({"project":{"name":"桌面备注","rootPaths":[
            r"\\wsl.localhost\Ubuntu-24.04\home\repo",
            r"\\wsl$\Ubuntu-24.04\home\another",
            r"\\other\share\repo",
            r"D:\repo"
        ]}});
        let found = projects(&hosts, &remote, &local, &Value::Null);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].public()["label"], "当前备注");
        assert_eq!(found[1].public()["label"], "桌面备注");
        assert_eq!(found[1].paths, ["/home/repo", "/home/another"]);
        assert_eq!(found[1].public()["kind"], "wsl-unc");
        assert_eq!(found[1].public()["showEmpty"], true);
    }
}
