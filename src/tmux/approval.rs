//! A screen is evidence, not a request ID. Require a matching live tool record as well.
use super::*;
use crate::transcript::{load_session_messages, NormalizedMessage};
use std::time::Instant;
#[derive(Default)]
pub struct Approvals(Mutex<HashMap<String, Observed>>);
struct Observed {
    token: String,
    instance: String,
    signature: String,
    seen: Instant,
    claimed: bool,
}
fn changed() -> AppError {
    AppError::new(
        409,
        "PROMPT_CHANGED",
        "Prompt changed or cannot be verified. Check the terminal.",
    )
}
fn instance(last: &NormalizedMessage, p: &Value, screen: &str) -> Option<String> {
    if last.kind != "tool_use" || last.role != "assistant" {
        return None;
    }
    let id = last.tool_id.as_ref().filter(|s| !s.is_empty())?;
    let input = last.tool_input.as_ref()?;
    let clean = strip_ansi_sequences(screen);
    let question = match last.tool_name.as_deref()? {
        "AskUserQuestion" => {
            let questions = input["questions"].as_array()?;
            if questions.len() != 1 {
                return None;
            }
            let q = &questions[0];
            let opts = q["options"].as_array()?;
            if opts.len() != p["options"].as_array()?.len()
                || opts
                    .iter()
                    .enumerate()
                    .any(|(i, o)| o["label"] != p["options"][i]["label"])
            {
                return None;
            }
            q["question"].as_str()?
        }
        "Bash" if p["kind"] == "approval" => input["command"].as_str()?,
        _ => return None,
    };
    if question.trim().is_empty()
        || !clean.lines().any(|l| l.trim() == question.trim())
        || !clean.contains('❯')
    {
        return None;
    }
    Some(id.clone())
}
fn signature(p: &Value) -> String {
    if !p.is_object() {
        return String::new();
    }
    let mut p = p.clone();
    p["id"] = Value::Null;
    p["checkedChoiceNumbers"] = Value::Null;
    format!("{:x}", Sha256::digest(p.to_string()))
}
fn evidence(path: &str, p: &Value, screen: &str) -> Option<String> {
    instance(load_session_messages(path).last()?, p, screen)
}
impl Approvals {
    fn register(&self, key: String, instance: String, sig: String) -> Option<String> {
        let mut map = self.0.lock().unwrap();
        if let Some(old) = map.get(&key) {
            if old.instance == instance {
                if old.claimed
                    || old.signature != sig
                    || old.seen.elapsed() > Duration::from_secs(120)
                {
                    return None;
                }
                return Some(old.token.clone());
            }
        }
        if map.len() >= 256 && !map.contains_key(&key) {
            return None;
        }
        let token = uuid::Uuid::new_v4().to_string();
        map.insert(
            key,
            Observed {
                token: token.clone(),
                instance,
                signature: sig,
                seen: Instant::now(),
                claimed: false,
            },
        );
        Some(token)
    }
    fn claim(&self, key: &str, token: &str, instance: &str, sig: &str) -> Result<(), AppError> {
        let mut map = self.0.lock().unwrap();
        let entry = map.get_mut(key).ok_or_else(changed)?;
        if entry.token != token
            || entry.instance != instance
            || entry.signature != sig
            || entry.claimed
            || entry.seen.elapsed() > Duration::from_secs(120)
        {
            return Err(changed());
        }
        entry.claimed = true;
        Ok(())
    }
    pub fn present(&self, session: &mut Value, path: Option<&str>, screen: &str) {
        let key = format!("{}:{}", session["id"], session["generation"]);
        let verified = session["transcriptAvailable"] == true && session["provider"] == "claude";
        let p = &mut session["pendingPrompt"];
        if !p.is_object() {
            return;
        }
        let token = if verified {
            path.and_then(|file| evidence(file, p, screen))
                .and_then(|id| self.register(key, id, signature(p)))
        } else {
            None
        };
        p["id"] = json!(token);
        p["manualOnly"] = json!(token.is_none());
    }
    pub async fn submit(
        &self,
        t: &VerifiedTmuxTarget,
        token: &str,
        choices: &[i64],
        authorized: impl Fn() -> bool,
    ) -> Result<Value, AppError> {
        let path = t.transcript_path.as_deref().ok_or_else(changed)?;
        let screen = capture_tmux_pane(t).await?;
        let p = parse_interactive_prompt(&screen).ok_or_else(changed)?;
        let id = evidence(path, &p, &screen).ok_or_else(changed)?;
        let sig = signature(&p);
        let key = format!("{}:{}", json!(jmux_session_id(&t.tmux)), json!(t.process));
        let n = p["options"].as_array().ok_or_else(changed)?.len() as i64;
        let multi = p["multiSelect"] == true;
        if choices.is_empty()
            || n > 9
            || (!multi && choices.len() != 1)
            || choices
                .iter()
                .any(|v| *v < 0 || *v > n || p["customOptionNumber"] == *v)
        {
            return Err(changed());
        }
        self.claim(&key, token, &id, &sig)?;
        let mut checked: Vec<i64> = p["checkedChoiceNumbers"]
            .as_array()
            .ok_or_else(changed)?
            .iter()
            .filter_map(Value::as_i64)
            .collect();
        let mut steps = Vec::new();
        if choices == [0] {
            steps.push("Escape".into());
        } else if multi {
            for i in 1..=n {
                if choices.contains(&i) != checked.contains(&i) {
                    steps.push(i.to_string());
                }
            }
            steps.push("Enter".into());
        } else {
            steps.push(choices[0].to_string());
        }
        for step in steps {
            revalidate(t).await?;
            let flags =
                read_tmux_pane_in_session(&t.tmux, &["#{pane_in_mode}", "#{synchronize-panes}"])
                    .await
                    .ok_or_else(changed)?;
            if flags[0] != "0" || !matches!(flags[1].as_str(), "0" | "off") {
                return Err(changed());
            }
            let live = capture_tmux_pane(t).await?;
            let now = parse_interactive_prompt(&live).ok_or_else(changed)?;
            if !same_step(&now, &sig, &checked)
                || evidence(path, &now, &live) != Some(id.clone())
                || !authorized()
            {
                return Err(changed());
            }
            require_tmux_success(
                &t.tmux,
                &[
                    "send-keys".into(),
                    "-t".into(),
                    t.tmux.pane_id.clone(),
                    step.clone(),
                ],
            )
            .await?;
            if let Ok(v) = step.parse::<i64>() {
                if checked.contains(&v) {
                    checked.retain(|n| *n != v);
                } else {
                    checked.push(v);
                    checked.sort_unstable();
                }
            }
        }
        Ok(json!({"action":"submitted"}))
    }
}
fn same_step(p: &Value, sig: &str, checked: &[i64]) -> bool {
    signature(p) == sig && p["checkedChoiceNumbers"] == json!(checked)
}
#[test]
fn instance_and_step_races() {
    let registry = Approvals::default();
    let sig = "verified";
    let token = registry
        .register("pane".into(), "first".into(), sig.into())
        .unwrap();
    assert!(registry.claim("pane", &token, "second", sig).is_err());
    registry.claim("pane", &token, "first", sig).unwrap();
    assert!(registry
        .register("pane".into(), "first".into(), sig.into())
        .is_none());
    assert!(registry.claim("pane", &token, "first", sig).is_err());
    let p = parse_interactive_prompt("Choose?\n❯ 1. [ ] A\n2. [ ] B").unwrap();
    let reordered = parse_interactive_prompt("Choose?\n❯ 1. [ ] B\n2. [ ] A").unwrap();
    assert!(!same_step(&reordered, &signature(&p), &[]));
    assert!(!same_step(&p, &signature(&p), &[1]));
    assert!(!same_step(&Value::Null, &signature(&p), &[1]));
    assert!(instance(&NormalizedMessage::default(), &p, "Choose?").is_none());
}
#[test]
fn requires_bound_question_and_exact_options() {
    let screen = "Choose?\n❯ 1. A\n2. B";
    let p = parse_interactive_prompt(screen).unwrap();
    let mut last = NormalizedMessage {
        kind: "tool_use".into(),
        role: "assistant".into(),
        tool_id: Some("instance1".into()),
        tool_name: Some("AskUserQuestion".into()),
        tool_input: Some(
            json!({"questions":[{"question":"Choose?","options":[{"label":"A"},{"label":"B"}]}]}),
        ),
        ..Default::default()
    };
    assert_eq!(instance(&last, &p, screen).as_deref(), Some("instance1"));
    last.kind = "tool_result".into();
    assert!(instance(&last, &p, screen).is_none());
    for (title, kind) in [
        ("Plan mode", "plan"),
        ("Review and submit", "review"),
        ("Permission", "approval"),
    ] {
        let parsed = parse_interactive_prompt(&format!("{title}\n❯ 1. A\n2. Other")).unwrap();
        assert_eq!(parsed["kind"], kind);
        assert_eq!(parsed["customOptionNumber"], 2);
    }
}
