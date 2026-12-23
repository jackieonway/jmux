use super::{
    actions::invalid,
    runtime::{stale, Runtime},
};
use crate::errors::AppError;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
fn skills(page: &Value, cwd: &str) -> Result<Vec<Value>, AppError> {
    let row = page["data"]
        .as_array()
        .and_then(|r| r.iter().find(|r| r["cwd"] == cwd))
        .ok_or_else(stale)?;
    Ok(row["skills"]
        .as_array()
        .ok_or_else(stale)?
        .iter()
        .filter(|s| s["enabled"] == true)
        .filter_map(|s| {
            let name = s["name"].as_str()?;
            let path = s["path"].as_str()?;
            let id = format!(
                "{:x}",
                Sha256::digest(json!([cwd, name, path, s["scope"], s["pluginId"]]).to_string())
            );
            Some(json!({"id":id,"name":name,"path":path,"scope":s["scope"],"description":s["description"]}))
        })
        .collect())
}
fn resolve(ids: &[Value], entries: &[Value]) -> Result<Vec<Value>, AppError> {
    if ids.len() > 8 {
        return Err(invalid());
    }
    ids.iter()
        .enumerate()
        .map(|(i, id)| {
            if !id.is_string() || ids[..i].contains(id) {
                return Err(invalid());
            }
            let s = entries.iter().find(|s| s["id"] == *id).ok_or_else(|| {
                AppError::new(
                    400,
                    "SKILL_CHANGED",
                    "Skill unavailable. Check your selection.",
                )
            })?;
            Ok(json!({"type":"skill","name":s["name"],"path":s["path"]}))
        })
        .collect()
}
impl Runtime {
    async fn skills(&self, thread: &Value, reload: bool) -> Result<Vec<Value>, AppError> {
        let cwd = thread["cwd"].as_str().ok_or_else(stale)?;
        skills(
            &self
                .call("skills/list", json!({"cwds":[cwd],"forceReload":reload}))
                .await?,
            cwd,
        )
    }
    async fn models(&self) -> Result<Vec<Value>, AppError> {
        let mut list = vec![];
        let mut cursor = Value::Null;
        for _ in 0..16 {
            let page = self
                .call(
                    "model/list",
                    json!({"includeHidden":false,"limit":100,"cursor":cursor}),
                )
                .await?;
            for m in page["data"].as_array().ok_or_else(stale)? {
                if m["hidden"] != true && m["model"].is_string() {
                    let efforts: Vec<_> = m["supportedReasoningEfforts"]
                        .as_array()
                        .into_iter()
                        .flatten()
                        .filter_map(|e| e["reasoningEffort"].as_str())
                        .collect();
                    list.push(json!({"model":m["model"],"efforts":efforts,"default":m["isDefault"],"defaultEffort":m["defaultReasoningEffort"],"description":m["description"]}))
                }
            }
            cursor = page["nextCursor"].clone();
            if cursor.is_null() {
                return Ok(list);
            }
        }
        Err(stale())
    }
    pub async fn goal(&self) -> Result<Value, AppError> {
        self.dispatch("thread/goal/get", json!({"threadId":self.thread}), None)
            .await
    }
    pub async fn options(&self, key: &str) -> Result<Value, AppError> {
        let thread = self.current().await?;
        if key == "skills" {
            Ok(json!({"skills":self.skills(&thread,false).await?}))
        } else {
            Ok(
                json!({"models":self.models().await?, "currentModel":thread["model"], "currentEffort":thread["reasoningEffort"]}),
            )
        }
    }
    pub(super) async fn selection(
        &self,
        body: &Value,
    ) -> Result<(Vec<Value>, Option<(Value, Value)>), AppError> {
        let model = &body["model"];
        let effort = &body["effort"];
        let option = if model.is_null() && effort.is_null() {
            None
        } else {
            if !body["expectedTurnId"].is_null() || !model.is_string() {
                return Err(invalid());
            }
            let list = self.models().await?;
            if !list.iter().any(|m| {
                m["model"] == *model
                    && (effort.is_null()
                        || m["efforts"].as_array().is_some_and(|v| v.contains(effort)))
            }) {
                return Err(invalid());
            }
            Some((model.clone(), effort.clone()))
        };
        let input = match body.get("skillIds") {
            None => vec![],
            Some(v) => {
                let ids = v
                    .as_array()
                    .filter(|ids| ids.len() <= 8)
                    .ok_or_else(invalid)?;
                resolve(ids, &self.skills(&self.current().await?, true).await?)?
            }
        };
        Ok((input, option))
    }
}
#[test]
fn different_sources() {
    let page = json!({"data":[{"cwd":"/tmp","skills":[{"name":"a","path":"1","enabled":true},{"name":"a","path":"2","enabled":true}]}]});
    let entries = skills(&page, "/tmp").unwrap();
    let id = entries[1]["id"].clone();
    let one = std::slice::from_ref(&id);
    assert_eq!(resolve(one, &entries).unwrap()[0]["path"], "2");
    assert!(resolve(one, &entries[..1]).is_err());
    assert!(resolve(&vec![id; 9], &entries).is_err());
    assert!(skills(&page, "/other").is_err());
}
