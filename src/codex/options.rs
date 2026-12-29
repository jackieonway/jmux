use super::{
    actions::invalid,
    runtime::{stale, Runtime},
};
use crate::errors::AppError;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
pub(super) fn skills(page: &Value, cwd: &str) -> Result<Vec<Value>, AppError> {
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
pub(super) fn resolve(ids: &[Value], entries: &[Value]) -> Result<Vec<Value>, AppError> {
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
#[tokio::test]
async fn model_catalog_follows_pages_and_keeps_efforts() {
    let rows=model_catalog(|q|async move {
        assert_eq!(q["includeHidden"],false);
        if q["cursor"].is_null(){Ok(json!({"data":[{"model":"one"},{"model":"hidden","hidden":true}],"nextCursor":"second"}))}
        else {assert_eq!(q["cursor"],"second"); Ok(json!({"data":[{"model":"team/two","description":"test","supportedReasoningEfforts":[{"reasoningEffort":"ultra"}]}]}))}
    }).await.expect("two pages");
    assert_eq!(rows.len(), 2);
    assert_eq!(rows[1]["model"], "team/two");
    assert_eq!(rows[1]["efforts"], json!(["ultra"]));
    assert_eq!(rows[1]["description"], "test");
}

async fn model_catalog<F, Fut>(mut fetch: F) -> Result<Vec<Value>, AppError>
where
    F: FnMut(Value) -> Fut,
    Fut: std::future::Future<Output = Result<Value, AppError>>,
{
    let mut list = vec![];
    let mut cursor = Value::Null;
    for _ in 0..16 {
        let page = fetch(json!({"includeHidden":false,"limit":100,"cursor":cursor})).await?;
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

impl super::CodexTasks {
    #[cfg(windows)]
    pub(super) async fn validate_initial_skills(
        &self,
        cwd: &str,
        ids: &[Value],
    ) -> Result<(), AppError> {
        let page = self
            .rpc("skills/list", json!({"cwds":[cwd],"forceReload":true}))
            .await?;
        resolve(ids, &skills(&page, cwd)?)?;
        Ok(())
    }
    pub async fn models(&self) -> Result<Vec<Value>, AppError> {
        model_catalog(|params| self.rpc("model/list", params)).await
    }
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
        model_catalog(|params| self.call("model/list", params)).await
    }
    pub async fn goal(&self) -> Result<Value, AppError> {
        #[cfg(windows)]
        self.current().await?;
        let result = self
            .dispatch("thread/goal/get", json!({"threadId":self.thread}), None)
            .await?;
        #[cfg(windows)]
        if result.get("goal").is_none()
            || (!result["goal"].is_null() && result["goal"]["threadId"] != self.thread)
        {
            return Err(stale());
        }
        #[cfg(not(windows))]
        if result["goal"]
            .get("threadId")
            .is_some_and(|id| id != &self.thread)
        {
            return Err(stale());
        }
        Ok(result)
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
                return Err(AppError::new(
                    409,
                    "MODEL_UNAVAILABLE",
                    "所选模型或强度已不可用，请重新选择。",
                ));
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
