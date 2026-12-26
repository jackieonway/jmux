use super::{
    actions::{invalid, Permit},
    runtime::{stale, Runtime},
    *,
};

fn description(p: &Value) -> String {
    ["command", "reason", "cwd", "grantRoot", "permissions"]
        .iter()
        .filter_map(|k| p.get(k))
        .filter(|v| !v.is_null())
        .map(|v| {
            v.as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| v.to_string())
        })
        .collect::<Vec<_>>()
        .join("\n")
}
pub fn card(q: &Value) -> Value {
    let p = &q["params"];
    let mut card = json!({"token":q["viewToken"],"kind":"unsupported"});
    match q["method"].as_str() {
        Some("item/commandExecution/requestApproval" | "item/fileChange/requestApproval")
            if !description(p).is_empty() =>
        {
            let choices: Vec<_> = ["accept", "decline", "cancel"]
                .into_iter()
                .filter(|x| {
                    p["availableDecisions"]
                        .as_array()
                        .map_or(*x != "cancel", |a| a.iter().any(|v| v == *x))
                })
                .collect();
            if !choices.is_empty() {
                card["kind"] = json!("approval");
                card["choices"] = json!(choices);
            }
        }
        Some("item/permissions/requestApproval")
            if p["permissions"].as_object().is_some_and(|o| !o.is_empty()) =>
        {
            card["kind"] = json!("permissions");
            card["choices"] = json!(["accept", "decline"]);
        }
        Some("item/tool/requestUserInput")
            if p["questions"].as_array().is_some_and(|a| {
                !a.is_empty()
                    && a.iter().all(|q| {
                        q["id"].is_string() && q["question"].is_string() && q["isSecret"] != true
                    })
            }) =>
        {
            card["kind"] = json!("questions");
            let mut questions = p["questions"].clone();
            for question in questions.as_array_mut().unwrap() {
                question.as_object_mut().unwrap().retain(|key, _| {
                    matches!(
                        key.as_str(),
                        "id" | "header" | "question" | "isOther" | "options" | "multiSelect"
                    )
                });
                if let Some(options) = question["options"].as_array_mut() {
                    for option in options {
                        if let Some(o) = option.as_object_mut() {
                            o.retain(|k, _| matches!(k.as_str(), "label" | "description"));
                        }
                    }
                }
            }
            card["questions"] = questions;
        }
        _ => return card,
    }
    card["description"] = json!(description(p));
    card
}
fn reply(q: &Value, answer: &Value) -> Result<Value, AppError> {
    let prompt = card(q);
    if let Some(choices) = prompt["choices"].as_array() {
        if !choices.contains(answer) {
            return Err(invalid());
        }
        if prompt["kind"] == "permissions" {
            return Ok(
                json!({"permissions":if answer=="accept"{q["params"]["permissions"].clone()}else{json!({})},"scope":"turn"}),
            );
        }
        return Ok(json!({"decision":answer}));
    }
    let mut answers = json!({});
    let questions = prompt["questions"].as_array().ok_or_else(invalid)?;
    if questions.is_empty()
        || questions.len() > 16
        || answer
            .as_object()
            .is_none_or(|map| map.len() != questions.len())
    {
        return Err(invalid());
    }
    for question in questions {
        let key = question["id"].as_str().ok_or_else(invalid)?;
        if key.is_empty() || answers.get(key).is_some() {
            return Err(invalid());
        }
        // A list of options is not permission to submit multiple choices.
        let selected = match &answer[key] {
            Value::String(value) => vec![value.as_str()],
            Value::Array(items)
                if question["multiSelect"] == true && question["options"].is_array() =>
            {
                items
                    .iter()
                    .map(|v| v.as_str().ok_or_else(invalid))
                    .collect::<Result<Vec<_>, _>>()?
            }
            _ => return Err(invalid()),
        };
        if selected.is_empty() || selected.iter().map(|s| s.len()).sum::<usize>() > 16000 {
            return Err(invalid());
        }
        let mut seen = std::collections::HashSet::new();
        for label in &selected {
            if label.trim().is_empty() || !seen.insert(label) {
                return Err(invalid());
            }
            if let Some(options) = question["options"].as_array() {
                if !options.iter().any(|v| v["label"] == *label) && question["isOther"] != true {
                    return Err(invalid());
                }
            }
        }
        answers[key] = json!({"answers":selected});
    }
    Ok(json!({"answers":answers}))
}
impl Runtime {
    /// 助手提问通过消息续写。重读最近问题，避免用已失效的卡片回答同轮另一题。
    pub(super) async fn check_question_reply(
        &self,
        body: &Value,
        text: &str,
    ) -> Result<Option<(String, u64)>, AppError> {
        let tag = "<send_user_message_question_reply>";
        if body.get("questionToken").is_none() && !text.trim_start().starts_with(tag) {
            return Ok(None);
        }
        let token = body["questionToken"].as_str().ok_or_else(invalid)?;
        let raw = text
            .trim()
            .strip_prefix(tag)
            .and_then(|v| v.strip_suffix("</send_user_message_question_reply>"))
            .ok_or_else(invalid)?;
        let answers: Value = serde_json::from_str(raw).map_err(|_| invalid())?;
        let replies = answers.as_array().ok_or_else(invalid)?;
        let thread = self.current().await?;
        let latest = self.latest().await?;
        if latest["id"] != body["lastStoredTurnId"] || latest["status"] == "interrupted" {
            return Err(stale());
        }
        let content = self.snapshot.lock().unwrap().content;
        let page = self.page(thread["historyMode"] == "legacy", None).await?;
        let prompt =
            history::pending_questions(&page["messages"], &latest["id"]).ok_or_else(stale)?;
        if prompt["token"] != token {
            return Err(stale());
        }
        let questions = prompt["questions"].as_array().ok_or_else(stale)?;
        if questions.len() != replies.len() {
            return Err(invalid());
        }
        for (question, reply) in questions.iter().zip(replies) {
            if reply["question"] != question["question"]
                || reply["answer"].as_str().is_none_or(|a| a.trim().is_empty())
                || reply.as_object().is_none_or(|v| v.len() != 2)
            {
                return Err(invalid());
            }
        }
        Ok(Some((token.to_owned(), content)))
    }
    pub async fn answer_for(
        &self,
        token: &str,
        body: &Value,
        permit: Permit,
    ) -> Result<Value, AppError> {
        let expected = body.get("expectedTurnId");
        if cfg!(windows) || expected.is_some() {
            let packet = self
                .snapshot
                .lock()
                .unwrap()
                .prompts
                .values()
                .find(|p| p["viewToken"] == token)
                .cloned()
                .ok_or_else(stale)?;
            if !packet["params"]["turnId"].is_string()
                || expected != Some(&packet["params"]["turnId"])
                || body.get("lastStoredTurnId") != expected
            {
                return Err(stale());
            }
        }
        self.answer(token, &body["answer"], permit).await
    }

    pub async fn answer(
        &self,
        token: &str,
        answer: &Value,
        permit: Permit,
    ) -> Result<Value, AppError> {
        let packet = self
            .snapshot
            .lock()
            .unwrap()
            .prompts
            .values()
            .find(|p| p["viewToken"] == token)
            .cloned()
            .ok_or_else(stale)?;
        #[cfg(windows)]
        self.current().await?;
        if let Some(turn) = packet["params"]["turnId"].as_str() {
            let latest = self.latest().await?;
            if latest["id"] != turn || latest["status"] != "inProgress" {
                return Err(stale());
            }
        }
        let result = reply(&packet, answer)?;
        self.dispatch(
            "@answer",
            json!({"id":packet["id"],"result":result}),
            Some(permit),
        )
        .await
    }
    pub async fn interrupt(&self, body: &Value, permit: Permit) -> Result<Value, AppError> {
        let turn = body["expectedTurnId"]
            .as_str()
            .filter(|v| !v.is_empty())
            .ok_or_else(invalid)?;
        let task = self.current().await?;
        let latest = self.latest().await?;
        if task["status"]["type"] != "active"
            || latest["id"] != turn
            || latest["status"] != "inProgress"
            || task["status"]["activeFlags"]
                .as_array()
                .is_some_and(|v| !v.is_empty())
        {
            return Err(stale());
        }
        {
            let s = self.snapshot.lock().unwrap();
            if !s.prompts.is_empty() || s.interrupt.as_deref() == Some(turn) {
                return Err(stale());
            }
        }
        self.dispatch(
            "turn/interrupt",
            json!({"threadId":self.thread,"turnId":turn}),
            Some(permit),
        )
        .await?;
        Ok(Value::Null)
    }
}
#[test]
fn unknown_not_answerable() {
    assert!(reply(&json!({"method":"unknown"}), &json!("accept")).is_err());
    let q = json!({"method":"item/commandExecution/requestApproval","params":{"command":"echo ok","availableDecisions":["decline"]}});
    assert!(reply(&q, &json!("accept")).is_err());
    assert_eq!(reply(&q, &json!("decline")).unwrap()["decision"], "decline");
}
#[test]
fn explicit_question_contract() {
    let mut packet = json!({"method":"item/tool/requestUserInput","params":{"questions":[{"id":"q","question":"sample","extra":"ignore","options":[{"label":"A","extra":1},{"label":"B"}]}]}});
    let check = |p: &Value, a: Value| reply(p, &json!({"q":a}));
    assert!(check(&packet, json!(["A", "B"])).is_err());
    assert!(check(&packet, json!("A")).is_ok());
    assert!(check(&packet, json!("C")).is_err());
    assert!(!card(&packet).to_string().contains("extra"));
    packet["params"]["questions"][0]["multiSelect"] = json!(true);
    assert_eq!(
        check(&packet, json!(["B", "A"])).unwrap()["answers"]["q"]["answers"],
        json!(["B", "A"])
    );
    for bad in [json!([]), json!(["A", "A"]), json!(["A", "C"])] {
        assert!(check(&packet, bad).is_err())
    }
    packet["params"]["questions"][0]["isOther"] = json!(true);
    assert!(check(&packet, json!("C")).is_ok());
    packet["params"]["questions"][0]["isSecret"] = json!(true);
    assert!(check(&packet, json!("C")).is_err());
}
