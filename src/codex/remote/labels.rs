//! 只为已授权的会话补充桌面显示信息。路径、线程标识和控制权限仍来自原会话。
use super::{catalog, digest, json, Value};
use crate::codex::CodexTasks;
use std::collections::HashMap;

pub(in crate::codex) struct Index {
    projects: HashMap<String, Value>,
    assignments: HashMap<String, String>,
    roots: Vec<(String, String)>,
}

fn normalize(path: &str) -> String {
    let path = path.strip_prefix(r"\\?\").unwrap_or(path);
    if path.as_bytes().get(1) == Some(&b':') {
        let mut path = path.replace('\\', "/");
        path[..1].make_ascii_uppercase();
        path
    } else {
        path.to_owned()
    }
}

impl Index {
    pub(in crate::codex) async fn load(client: &CodexTasks, host: Option<&str>) -> Option<Self> {
        let home = client.socket_path.parent()?.parent()?.to_owned();
        let host = host.map(str::to_owned);
        tokio::task::spawn_blocking(move || {
            let settings = catalog::settings(&home, true)?;
            Some(Self::new(&settings, host.as_deref()))
        })
        .await
        .ok()?
    }

    fn new(data: &Value, host: Option<&str>) -> Self {
        let mut index = Self {
            projects: HashMap::new(),
            assignments: HashMap::new(),
            roots: Vec::new(),
        };
        let order: HashMap<_, _> = data["project-order"]
            .as_array()
            .into_iter()
            .flatten()
            .enumerate()
            .filter_map(|(i, id)| Some((id.as_str()?, i)))
            .collect();
        let mut add = |p: &Value, name: &Value, roots: &[Value]| {
            let Some(id) = p["id"].as_str().filter(|s| !s.is_empty()) else {
                return;
            };
            let Some(name) = name
                .as_str()
                .map(str::trim)
                .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
            else {
                return;
            };
            let key = host.map_or_else(
                || catalog::desktop_project_key(id),
                |host| digest(json!([host, id])),
            );
            let mut project = json!({"id":key,"name":name,"order":order.get(id)});
            for root in roots.iter().filter_map(Value::as_str) {
                if root.starts_with('/')
                    || root.as_bytes().get(1) == Some(&b':')
                    || root.starts_with(r"\\?\")
                {
                    let mut path = normalize(root);
                    let min = if path.starts_with('/') { 1 } else { 3 };
                    while path.len() > min && path.ends_with('/') {
                        path.pop();
                    }
                    if project["root"].is_null() {
                        project["root"] = json!(path);
                    }
                    index.roots.push((path, id.into()));
                }
            }
            index.projects.insert(id.into(), project);
        };
        if let Some(host) = host {
            for p in data["remote-projects"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| p["hostId"] == host)
            {
                add(p, &p["label"], std::slice::from_ref(&p["remotePath"]));
            }
        } else if let Some(projects) = data["local-projects"].as_object() {
            for p in projects.values() {
                if let Some(roots) = p["rootPaths"].as_array() {
                    add(p, &p["name"], roots);
                }
            }
        }
        index
            .roots
            .sort_by_key(|(path, _)| std::cmp::Reverse(path.len()));
        if let Some(assignments) = data["thread-project-assignments"].as_object() {
            for (thread, a) in assignments {
                let Some(id) = a["projectId"].as_str() else {
                    continue;
                };
                let member = &data["thread-project-membership-host-ids"][thread];
                let same_host = match host {
                    Some(h) => a["projectKind"] == "remote" && a["hostId"] == h,
                    None => a["projectKind"] == "local",
                };
                if same_host
                    && (member.is_null() || member == host.unwrap_or("local"))
                    && index.projects.contains_key(id)
                {
                    index.assignments.insert(thread.clone(), id.into());
                }
            }
        }
        index
    }

    // 仅给已获新建权限的目标主机返回快捷入口。点击后仍走目录身份校验。
    pub(super) fn shortcuts(&self) -> Vec<Value> {
        let mut rows: Vec<_> = self
            .roots
            .iter()
            .filter_map(|(root, id)| {
                let path = root.as_str();
                if !path.starts_with('/') || !super::folders::valid_path(path) {
                    return None;
                }
                let project = self.projects.get(id)?;
                Some((
                    project["order"].as_u64().unwrap_or(u64::MAX),
                    json!({"path":path,"label":project["name"]}),
                ))
            })
            .collect();
        rows.sort_by_key(|(order, _)| *order);
        rows.into_iter().map(|(_, row)| row).collect()
    }

    pub(super) fn find(&self, thread: &str, cwd: &str) -> Option<Value> {
        let assigned = self.assignments.get(thread);
        let path = normalize(cwd);
        // 多根项目优先选中覆盖本次会话的最具体根。显式归属的工作树可位于根外。
        let matched = self.roots.iter().find(|(root, id)| {
            assigned.is_none_or(|a| a == id)
                && path.strip_prefix(root).is_some_and(|tail| {
                    root.ends_with('/') || tail.is_empty() || tail.starts_with('/')
                })
        });
        let id = assigned.or_else(|| matched.map(|(_, id)| id))?;
        let mut project = self.projects.get(id)?.clone();
        if let Some((root, _)) = matched {
            project["root"] = json!(root);
        }
        Some(project)
    }
}

pub(in crate::codex) async fn local(client: &CodexTasks, rows: &mut Vec<Value>) {
    if rows.is_empty() {
        return;
    }
    let Some(home) = client
        .socket_path
        .parent()
        .and_then(std::path::Path::parent)
        .map(std::path::Path::to_owned)
    else {
        return;
    };
    let path = home.clone();
    let Ok(Some(settings)) =
        tokio::task::spawn_blocking(move || catalog::settings(&path, true)).await
    else {
        return;
    };
    catalog::label_local_tasks(&settings, &home, rows);
    let index = Index::new(&settings, None);
    for row in rows {
        let (Some(id), Some(cwd)) = (row["id"].as_str(), row["cwd"].as_str()) else {
            continue;
        };
        let Some(project) = index.find(id, cwd) else {
            continue;
        };
        if row["desktopProject"].is_null() {
            row["desktopProject"] = project;
        } else if row["desktopProject"]["id"] == project["id"] {
            row["desktopProject"]["order"] = project["order"].clone();
            row["desktopProject"]["root"] = project["root"].clone();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_project_labels() {
        let data = json!({
            "local-projects":{"l":{"id":"l","name":"本地项目","rootPaths":[r"D:\work\app","C:/other"]}},
            "remote-projects":[
                {"id":"a","hostId":"one","remotePath":"/work/app","label":"远程项目"},
                {"id":"b","hostId":"one","remotePath":"/work/app/sub","label":"子项目"},
                {"id":"c","hostId":"two","remotePath":"/work/app","label":"另一台主机"}
            ],
            "project-order":["b","l","a"],
            "thread-project-assignments":{
                "assigned":{"projectId":"a","projectKind":"remote","hostId":"one"},
                "wrong":{"projectId":"a","projectKind":"remote","hostId":"one"},
                "local":{"projectId":"l","projectKind":"local"}
            },
            "thread-project-membership-host-ids":{"assigned":"one","wrong":"two","local":"local"}
        });
        let local = Index::new(&data, None);
        let project = local.find("other", "d:/work/app/src").unwrap();
        assert_eq!(project["name"], "本地项目");
        assert_eq!(project["order"], 1);
        assert_eq!(project["root"], "D:/work/app");
        assert_eq!(
            local.find("local", "D:/worktree").unwrap()["name"],
            "本地项目"
        );
        assert_eq!(local.find("other", "C:/other").unwrap()["root"], "C:/other");
        let one = Index::new(&data, Some("one"));
        assert_eq!(
            one.shortcuts(),
            vec![
                json!({"path":"/work/app/sub","label":"子项目"}),
                json!({"path":"/work/app","label":"远程项目"})
            ]
        );
        assert_eq!(
            one.find("assigned", "/work/app/sub").unwrap()["name"],
            "远程项目"
        );
        assert_eq!(one.find("other", "/work/app/sub/src").unwrap()["order"], 0);
        assert!(one.find("wrong", "/work/app2").is_none());
        let two = Index::new(&data, Some("two"));
        assert_eq!(
            two.find("assigned", "/work/app").unwrap()["name"],
            "另一台主机"
        );
        assert!(two.find("assigned", "/worktree").is_none());
    }
}
