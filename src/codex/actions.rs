use super::{
    runtime::{stale, Runtime},
    *,
};
use crate::{capabilities::Capability, state::AppState};
use base64::Engine;
use std::sync::Arc;

#[derive(Clone)]
pub struct Permit {
    pub state: Arc<AppState>,
    pub session: Session,
    pub view: String,
    pub revision: u64,
    pub cap: Capability,
}
impl Permit {
    pub fn verify(&self, rt: &Runtime) -> Result<(), AppError> {
        let s = &self.session;
        if !self.cap.enabled()
            || s.expires_at_seconds <= crate::util::now_ms() / 1000
            || self
                .state
                .db
                .session_version(s.user.id, s.credential_id.as_deref())
                != Some(s.version)
        {
            return Err(stale());
        }
        rt.verify(s, &self.view)?;
        rt.check(self.revision)
    }
}
pub fn invalid() -> AppError {
    AppError::new(400, "INVALID_REQUEST", "Invalid task action.")
}
pub(super) fn validate_turn(
    body: &Value,
    thread: &Value,
    latest: &Value,
) -> Result<&'static str, AppError> {
    if thread["externalRunning"] == true {
        return Err(stale());
    }
    let wanted = body.get("expectedTurnId").ok_or_else(invalid)?;
    let last = body.get("lastStoredTurnId").ok_or_else(invalid)?;
    if *last != latest["id"] {
        return Err(stale());
    }
    let status = &thread["status"];
    if status["activeFlags"]
        .as_array()
        .is_some_and(|flags| !flags.is_empty())
    {
        return Err(stale());
    }
    match status["type"].as_str() {
        Some("idle" | "notLoaded") if wanted.is_null() && latest["status"] != "inProgress" => {
            Ok("turn/start")
        }
        Some("active")
            if wanted.is_string()
                && *wanted == latest["id"]
                && latest["status"] == "inProgress" =>
        {
            Ok("turn/steer")
        }
        _ => Err(stale()),
    }
}
impl Runtime {
    async fn prepare(
        &self,
        body: &Value,
        mut permit: Permit,
    ) -> Result<(&'static str, Permit), AppError> {
        let thread = self.current().await?;
        if body
            .get("expectedRoot")
            .is_some_and(|cwd| cwd != &thread["cwd"])
        {
            return Err(stale());
        }
        let method = validate_turn(body, &thread, &self.latest().await?)?;
        if !self.snapshot.lock().unwrap().prompts.is_empty() {
            return Err(stale());
        }
        if thread["status"]["type"] == "notLoaded" {
            let res = self
                .dispatch(
                    "thread/resume",
                    json!({"threadId":self.thread,"excludeTurns":true}),
                    Some(permit.clone()),
                )
                .await?;
            if res["thread"]["id"] != self.thread {
                return Err(stale());
            }
            #[cfg(windows)]
            let _pin = self.pin_workspace(res["thread"]["cwd"].as_str().ok_or_else(stale)?)?;
            let _ = self.subscribed.set(());
            permit.revision = self.revision();
            let resumed = self.current().await?;
            if resumed["cwd"] != thread["cwd"]
                || resumed["status"]["type"] != "idle"
                || validate_turn(body, &resumed, &self.latest().await?)? != method
            {
                return Err(stale());
            }
        }
        Ok((method, permit))
    }
    pub async fn command(&self, body: &Value, permit: Permit) -> Result<Value, AppError> {
        let cmd = body["command"].as_str().ok_or_else(invalid)?;
        if cmd == "archive" {
            let thread = self.current().await?;
            #[cfg(windows)]
            let _pin = {
                if thread["externalRunning"] == true || thread["cwd"] != body["expectedRoot"] {
                    return Err(stale());
                }
                self.verify_workspace()?
            };
            if !matches!(
                thread["status"]["type"].as_str(),
                Some("idle" | "notLoaded")
            ) || !body["expectedTurnId"].is_null()
                || body.get("lastStoredTurnId") != Some(&self.latest().await?["id"])
                || !self.snapshot.lock().unwrap().prompts.is_empty()
            {
                return Err(stale());
            }
            let result = self
                .dispatch(
                    "thread/archive",
                    json!({"threadId":self.thread}),
                    Some(permit),
                )
                .await?;
            return Ok(json!({"ok":true,"result":result}));
        }
        let (method, params) = match cmd {
            "clear" => {
                let current = self.current().await?;
                if current["externalRunning"] == true
                    || body.get("lastStoredTurnId") != Some(&self.latest().await?["id"])
                {
                    return Err(stale());
                }
                let cwd = current["cwd"]
                    .as_str()
                    .filter(|p| std::path::Path::new(p).is_absolute())
                    .ok_or_else(stale)?;
                return self.fresh(cwd, permit).await;
            }
            "goal" => {
                let objective = body["objective"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty() && s.len() <= 16000)
                    .ok_or_else(invalid)?;
                (
                    "thread/goal/set",
                    json!({"threadId":self.thread,"objective":objective,"origin":"user"}),
                )
            }
            "goal_pause" | "goal_resume" => (
                "thread/goal/set",
                json!({"threadId":self.thread,"status":if cmd == "goal_pause" {"paused"} else {"active"},"origin":"user"}),
            ),
            "goal_delete" => (
                "thread/goal/clear",
                json!({"threadId":self.thread,"origin":"user"}),
            ),
            "compact" => ("thread/compact/start", json!({"threadId":self.thread})),
            "review" => {
                let target = match body["instructions"]
                    .as_str()
                    .map(str::trim)
                    .filter(|s| !s.is_empty())
                {
                    Some(s) if s.len() <= 16000 => json!({"type":"custom","instructions":s}),
                    Some(_) => return Err(invalid()),
                    None => json!({"type":"uncommittedChanges"}),
                };
                (
                    "review/start",
                    json!({"threadId":self.thread,"target":target}),
                )
            }
            _ => return Err(invalid()),
        };
        let goal_command = cmd.starts_with("goal");
        if !goal_command && !body["expectedTurnId"].is_null() {
            return Err(stale());
        }
        let mut expected = body.clone();
        if !goal_command {
            expected["expectedTurnId"] = Value::Null;
        }
        let (action, permit) = self.prepare(&expected, permit).await?;
        if !goal_command && action != "turn/start" {
            return Err(stale());
        }
        let result = self.dispatch(method, params, Some(permit)).await?;
        #[cfg(windows)]
        if goal_command {
            let current = self.goal().await?;
            let goal = &current["goal"];
            let confirmed = match cmd {
                "goal_delete" => result["cleared"] == true && goal.is_null(),
                "goal_pause" => goal["status"] == "paused",
                "goal_resume" => goal["status"] == "active",
                _ => goal["objective"]
                    .as_str()
                    .is_some_and(|s| Some(s) == body["objective"].as_str().map(str::trim)),
            };
            if !confirmed || (!goal.is_null() && goal["threadId"] != self.thread) {
                return Err(stale());
            }
            return Ok(json!({"ok":true,"result":current}));
        } else if cmd == "review"
            && (result["reviewThreadId"] != self.thread || !result["turn"]["id"].is_string())
        {
            return Err(stale());
        }
        Ok(json!({"ok":true,"result":result}))
    }
    pub async fn send_message(&self, body: &Value, permit: Permit) -> Result<Value, AppError> {
        let text = body["text"].as_str().ok_or_else(invalid)?;
        let images = if body["images"].is_null() {
            vec![]
        } else {
            if !Capability::Upload.enabled() {
                return Err(AppError::new(403, "UPLOAD_DISABLED", "Uploads disabled."));
            }
            let raw = body["images"].clone();
            static LIMIT: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(2);
            let slot = LIMIT.try_acquire().map_err(|_| runtime::busy())?;
            tokio::task::spawn_blocking(move || {
                let _slot = slot;
                let decoded = crate::transcript::validate_incoming_images(Some(&raw))?;
                if decoded.iter().any(|i| !crate::uploads::decodable(&i.bytes)) {
                    return Err(invalid());
                }
                Ok(decoded)
            })
            .await
            .map_err(|_| invalid())??
        };
        let attachments = if body["attachments"].is_null() {
            vec![]
        } else {
            if !Capability::Upload.enabled() {
                return Err(invalid());
            }
            let values = body["attachments"]
                .as_array()
                .filter(|a| a.len() <= 4)
                .ok_or_else(invalid)?;
            let mut result = Vec::new();
            for value in values {
                let name = value["name"]
                    .as_str()
                    .filter(|n| {
                        !n.is_empty()
                            && n.len() <= 255
                            && !n.chars().any(|c| c.is_control() || c == '/' || c == '\\')
                    })
                    .ok_or_else(invalid)?;
                let data = value["data"]
                    .as_str()
                    .filter(|s| s.len() <= 14_000_000)
                    .ok_or_else(invalid)?;
                let bytes = base64::engine::general_purpose::STANDARD
                    .decode(data)
                    .map_err(|_| invalid())?;
                if bytes.is_empty() || bytes.len() > 10 * 1024 * 1024 {
                    return Err(invalid());
                }
                result.push((name.to_owned(), bytes));
            }
            result
        };
        if images.len() + attachments.len() > 4 {
            return Err(invalid());
        }
        if text.encode_utf16().count() > 16000 {
            return Err(invalid());
        }
        let (mut input, options) = self.selection(body).await?;
        if text.trim().is_empty() && images.is_empty() && attachments.is_empty() && input.is_empty()
        {
            return Err(invalid());
        }
        let question = self.check_question_reply(body, text).await?;
        let (method, permit) = self.prepare(body, permit).await?;
        if !text.trim().is_empty() {
            input.push(json!({"type":"text","text":text,"text_elements":[]}));
        }
        #[cfg(windows)]
        let remote = self.remote.is_some();
        #[cfg(not(windows))]
        let remote = false;
        let files = if remote {
            #[cfg(windows)]
            {
                for image in &images {
                    let mime = crate::transcript::sniff_raster_media_type(&image.bytes)
                        .ok_or_else(invalid)?;
                    let encoded = base64::engine::general_purpose::STANDARD.encode(&image.bytes);
                    input.push(
                        json!({"type":"image","url":format!("data:{mime};base64,{encoded}")}),
                    );
                }
                if !attachments.is_empty() {
                    let stored = super::remote::files::upload(self, &permit, &attachments).await?;
                    let manifest = stored
                        .iter()
                        .map(|(n, p)| format!("{n}: {p}"))
                        .collect::<Vec<_>>()
                        .join("\n");
                    input.push(json!({"type":"text","text":format!("用户上传的附件（请按需读取）：\n{manifest}"),"text_elements":[]}));
                }
            }
            crate::uploads::Staged::default()
        } else {
            let bucket = crate::uploads::bucket(&self.thread);
            let mut files = crate::uploads::Staged::create(&bucket, &images)?;
            let image_paths = files.0.clone();
            let stored = files.add_files(&bucket, &attachments)?;
            for path in &image_paths {
                input.push(json!({"type":"localImage","path":path}));
            }
            if !stored.is_empty() {
                let manifest = stored
                    .iter()
                    .map(|(name, path)| format!("{}: {}", name, path.display()))
                    .collect::<Vec<_>>()
                    .join("\n");
                input.push(
                json!({"type":"text","text":format!("用户上传的附件（请按需读取）：\n{manifest}"),"text_elements":[]}),
            );
            }
            files
        };
        let mut params = json!({"threadId":self.thread,"input":input});
        if let Some((model, effort)) = options {
            if method != "turn/start" {
                return Err(invalid());
            }
            params["model"] = model;
            if !effort.is_null() {
                params["effort"] = effort;
            }
        }
        if method == "turn/steer" {
            params["expectedTurnId"] = body["expectedTurnId"].clone();
        }
        #[cfg(windows)]
        let selected = (params["model"].clone(), params["effort"].clone());
        self.dispatch_staged(method, params, Some(permit), files, question)
            .await?;
        #[cfg(windows)]
        if let Some(scope) = &self.remote {
            if selected.0.is_string() {
                scope.selected(selected.0, selected.1);
            }
        }
        Ok(Value::Null)
    }
}
#[test]
fn target_matrix() {
    let idle = json!({"status":{"type":"idle"}});
    let running = json!({"status":{"type":"active"}});
    let mut body = json!({"expectedTurnId":null,"lastStoredTurnId":null});
    assert_eq!(
        validate_turn(&body, &idle, &Value::Null).unwrap(),
        "turn/start"
    );
    assert!(validate_turn(&body, &idle, &json!({"id":"external"})).is_err());
    let mut saved = json!({"status":{"type":"notLoaded"}});
    assert_eq!(
        validate_turn(&body, &saved, &Value::Null).unwrap(),
        "turn/start"
    );
    saved["externalRunning"] = json!(true);
    assert!(validate_turn(&body, &saved, &Value::Null).is_err());
    let latest = json!({"id":"r","status":"inProgress"});
    body["lastStoredTurnId"] = json!("r");
    body["expectedTurnId"] = json!("r");
    assert_eq!(
        validate_turn(&body, &running, &latest).unwrap(),
        "turn/steer"
    );
    assert!(validate_turn(&body, &idle, &latest).is_err());
    assert!(validate_turn(&json!({"message":"old"}), &idle, &Value::Null).is_err());
}
