// SPDX-License-Identifier: MIT
//! Read-only presentation of Claude Code transcripts: JSONL normalization,
//! mobile turn shaping, cursor paging, workspace files, skills, and raster
//! upload validation/staging.

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};

use base64::Engine;
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::errors::AppError;
use crate::util::{now_ms, random_bytes};

pub const TEXT_LIMIT: usize = 24_000;
pub const TOOL_LIMIT: usize = 2_000;
const SUMMARY_LIMIT: usize = 160;
pub const MAX_SEND_IMAGES: usize = 4;
pub const MAX_SEND_IMAGE_BYTES: usize = 10 * 1024 * 1024;
pub const UPLOAD_TTL_MS: i64 = 24 * 60 * 60 * 1000;

#[derive(Debug, Clone)]
pub struct ToolImage {
    pub media_type: String,
    pub data: String,
}

#[derive(Debug, Clone)]
pub struct ToolResult {
    pub content: String,
    pub is_error: bool,
    pub images: Vec<ToolImage>,
}

#[derive(Debug, Clone, Default)]
pub struct NormalizedMessage {
    pub id: String,
    pub kind: String,
    pub role: String,
    pub content: String,
    pub display_text: Option<String>,
    pub timestamp: String,
    pub tool_name: Option<String>,
    pub tool_input: Option<Value>,
    pub tool_result: Option<ToolResult>,
    pub tool_id: Option<String>,
    pub command_name: Option<String>,
    pub command_args: Option<String>,
    pub images: Vec<Value>,
    pub is_local_command: bool,
    pub notice_summary: Option<String>,
    pub notice_status: Option<String>,
    /// Model the assistant message was generated with, when the transcript
    /// records one (`message.model`). Drives active-model detection.
    pub model: Option<String>,
}

pub fn clip(value: &str, limit: usize) -> (String, bool) {
    if value.chars().count() <= limit {
        return (value.to_string(), false);
    }
    let truncated: String = value.chars().take(limit).collect();
    (format!("{truncated}\n…"), true)
}

fn one_line(value: &str) -> String {
    let collapsed: String = value.split_whitespace().collect::<Vec<_>>().join(" ");
    if collapsed.chars().count() > SUMMARY_LIMIT {
        let mut out: String = collapsed.chars().take(SUMMARY_LIMIT - 1).collect();
        out.push('…');
        out
    } else {
        collapsed
    }
}

fn parse_maybe_json(input: &Value) -> Value {
    match input {
        Value::String(text) => {
            let trimmed = text.trim();
            if trimmed.starts_with('{') || trimmed.starts_with('[') {
                serde_json::from_str(trimmed).unwrap_or_else(|_| input.clone())
            } else {
                input.clone()
            }
        }
        other => other.clone(),
    }
}

fn command_text(value: &Value) -> Option<String> {
    match value {
        Value::String(s) if !s.trim().is_empty() => Some(s.clone()),
        Value::Array(parts) => {
            let strings: Vec<&str> = parts.iter().filter_map(|p| p.as_str()).collect();
            if strings.len() != parts.len() {
                return None;
            }
            if let Some(pos) = strings.iter().position(|p| *p == "-lc" || *p == "-c") {
                if let Some(cmd) = strings.get(pos + 1) {
                    return Some((*cmd).to_string());
                }
            }
            Some(strings.join(" "))
        }
        _ => None,
    }
}

pub fn summarize_tool_input(_tool_name: &str, raw_input: &Value) -> String {
    let input = parse_maybe_json(raw_input);
    if let Some(record) = input.as_object() {
        if let Some(cmd) = record
            .get("command")
            .and_then(command_text)
            .or_else(|| record.get("cmd").and_then(command_text))
        {
            return one_line(&cmd);
        }
        for key in [
            "file_path",
            "filePath",
            "path",
            "notebook_path",
            "pattern",
            "url",
            "query",
            "description",
            "prompt",
            "skill",
        ] {
            if let Some(v) = record.get(key).and_then(|v| v.as_str()) {
                if !v.trim().is_empty() {
                    return one_line(v);
                }
            }
        }
        if let Some(todos) = record.get("todos").and_then(|v| v.as_array()) {
            return format!("{} item(s)", todos.len());
        }
        if let Some(questions) = record.get("questions").and_then(|v| v.as_array()) {
            return format!("{} question(s)", questions.len());
        }
        return String::new();
    }
    if let Some(text) = input.as_str() {
        let first = text
            .lines()
            .map(|l| l.trim())
            .find(|l| !l.is_empty())
            .unwrap_or("");
        return one_line(first);
    }
    String::new()
}

fn format_tool_input(raw_input: &Value) -> String {
    let input = parse_maybe_json(raw_input);
    if input.is_null() || input == Value::String(String::new()) {
        return String::new();
    }
    match &input {
        Value::String(s) => s.clone(),
        other => serde_json::to_string_pretty(other).unwrap_or_default(),
    }
}

fn ask_questions_of(tool_name: &str, raw_input: &Value) -> Option<Vec<Value>> {
    if tool_name != "AskUserQuestion" {
        return None;
    }
    let input = parse_maybe_json(raw_input);
    let record = input.as_object()?;
    let questions = record.get("questions")?.as_array()?;
    let mut out = Vec::new();
    for raw_question in questions.iter().take(4) {
        let Some(q) = raw_question.as_object() else {
            continue;
        };
        let Some(question_text) = q.get("question").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(raw_options) = q.get("options").and_then(|v| v.as_array()) else {
            continue;
        };
        let mut options = Vec::new();
        for raw_option in raw_options.iter().take(8) {
            let Some(option) = raw_option.as_object() else {
                continue;
            };
            let Some(label) = option.get("label").and_then(|v| v.as_str()) else {
                continue;
            };
            if label.chars().count() > 1000 {
                continue;
            }
            let mut item = Map::new();
            item.insert("label".into(), Value::String(label.to_string()));
            if let Some(desc) = option
                .get("description")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                item.insert("description".into(), Value::String(clip(desc, 1000).0));
            }
            if let Some(preview) = option
                .get("preview")
                .and_then(|v| v.as_str())
                .filter(|s| !s.trim().is_empty())
            {
                let (text, truncated) = clip(preview, 4000);
                item.insert("preview".into(), Value::String(text));
                if truncated {
                    item.insert("previewTruncated".into(), Value::Bool(true));
                }
            }
            options.push(Value::Object(item));
        }
        if options.is_empty() {
            continue;
        }
        let mut turn = Map::new();
        turn.insert(
            "question".into(),
            Value::String(clip(question_text, 1000).0),
        );
        if let Some(header) = q
            .get("header")
            .and_then(|v| v.as_str())
            .filter(|s| !s.trim().is_empty())
        {
            turn.insert("header".into(), Value::String(header.to_string()));
        }
        turn.insert(
            "multiSelect".into(),
            Value::Bool(
                q.get("multiSelect")
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
            ),
        );
        turn.insert("options".into(), Value::Array(options));
        out.push(Value::Object(turn));
    }
    if out.is_empty() {
        None
    } else {
        Some(out)
    }
}

fn tool_image_info(image: &ToolImage) -> Option<(u64, String)> {
    let bytes = decode_tool_image(&image.media_type, &image.data)?;
    if bytes.is_empty() || bytes.len() > 20 * 1024 * 1024 {
        return None;
    }
    Some((bytes.len() as u64, image.media_type.clone()))
}

fn user_images_of(message: &NormalizedMessage) -> Vec<Value> {
    if message.role != "user" {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (index, attachment) in message.images.iter().enumerate() {
        if let Some(data) = attachment.get("data").and_then(|v| v.as_str()) {
            if let Some(media) = infer_renderable_user_image_media_type(data) {
                out.push(json!({ "index": index, "mediaType": media }));
            }
        }
    }
    out
}

/// Serializes normalized messages into compact mobile turns.
pub fn to_mobile_turns(messages: &[NormalizedMessage]) -> Vec<Value> {
    let mut turns = Vec::new();
    for message in messages {
        let id = message.id.clone();
        let timestamp = if message.timestamp.is_empty() {
            "1970-01-01T00:00:00.000Z"
        } else {
            message.timestamp.as_str()
        };
        match message.kind.as_str() {
            "text" | "local_command" => {
                let raw = if message.is_local_command {
                    let name = message.command_name.as_deref().unwrap_or("");
                    let args = message.command_args.as_deref().unwrap_or("");
                    format!("{name} {args}").trim().to_string()
                } else {
                    message
                        .display_text
                        .clone()
                        .unwrap_or_else(|| message.content.clone())
                };
                let images = message.images.len();
                if raw.trim().is_empty() && images == 0 {
                    continue;
                }
                let (text, truncated) = clip(&raw, TEXT_LIMIT);
                let mut turn = Map::new();
                turn.insert("id".into(), Value::String(id));
                turn.insert("kind".into(), Value::String("text".into()));
                turn.insert(
                    "role".into(),
                    Value::String(if message.role == "user" {
                        "user".into()
                    } else {
                        "assistant".into()
                    }),
                );
                turn.insert("content".into(), Value::String(text));
                turn.insert("timestamp".into(), Value::String(timestamp.to_string()));
                if truncated {
                    turn.insert("truncated".into(), Value::Bool(true));
                }
                if images > 0 {
                    turn.insert("imageCount".into(), json!(images));
                }
                if let Some(cmd) = message
                    .command_name
                    .as_ref()
                    .filter(|c| !c.trim().is_empty())
                {
                    turn.insert("commandName".into(), Value::String(cmd.trim().to_string()));
                }
                let user_images = user_images_of(message);
                if !user_images.is_empty() {
                    turn.insert("userImages".into(), Value::Array(user_images));
                }
                turns.push(Value::Object(turn));
            }
            "thinking" => {
                if message.content.trim().is_empty() {
                    continue;
                }
                let (text, truncated) = clip(&message.content, TEXT_LIMIT);
                let mut turn = Map::new();
                turn.insert("id".into(), Value::String(id));
                turn.insert("kind".into(), Value::String("thinking".into()));
                turn.insert("role".into(), Value::String("assistant".into()));
                turn.insert("content".into(), Value::String(text));
                turn.insert("timestamp".into(), Value::String(timestamp.to_string()));
                if truncated {
                    turn.insert("truncated".into(), Value::Bool(true));
                }
                turns.push(Value::Object(turn));
            }
            "tool_use" => {
                let tool_name = message.tool_name.clone().unwrap_or_else(|| "Tool".into());
                let raw_input = message.tool_input.clone().unwrap_or(Value::Null);
                let (input_text, input_truncated) =
                    clip(&format_tool_input(&raw_input), TOOL_LIMIT);
                let mut turn = Map::new();
                turn.insert("id".into(), Value::String(id));
                turn.insert("kind".into(), Value::String("tool".into()));
                turn.insert("role".into(), Value::String("tool".into()));
                turn.insert("content".into(), Value::String(String::new()));
                turn.insert("timestamp".into(), Value::String(timestamp.to_string()));
                turn.insert("toolName".into(), Value::String(tool_name.clone()));
                turn.insert(
                    "toolSummary".into(),
                    Value::String(summarize_tool_input(&tool_name, &raw_input)),
                );
                turn.insert("toolInput".into(), Value::String(input_text));
                if input_truncated {
                    turn.insert("truncated".into(), Value::Bool(true));
                }
                if let Some(result) = &message.tool_result {
                    if !result.content.is_empty() {
                        let (content, truncated) = clip(&result.content, TOOL_LIMIT);
                        turn.insert(
                            "toolResult".into(),
                            json!({ "content": content, "isError": result.is_error, "truncated": truncated }),
                        );
                    } else {
                        turn.insert("toolResult".into(), Value::Null);
                    }
                } else {
                    turn.insert("toolResult".into(), Value::Null);
                }
                if let Some(tool_id) = &message.tool_id {
                    if let Some(result) = &message.tool_result {
                        let mut images = Vec::new();
                        for (index, image) in result.images.iter().enumerate() {
                            if let Some((bytes, media_type)) = tool_image_info(image) {
                                images.push(json!({ "index": index, "mediaType": media_type, "bytes": bytes }));
                            }
                        }
                        if !images.is_empty() {
                            turn.insert("toolId".into(), Value::String(tool_id.clone()));
                            turn.insert("toolImages".into(), Value::Array(images));
                        }
                    }
                }
                if let Some(questions) = ask_questions_of(&tool_name, &raw_input) {
                    turn.insert("askQuestions".into(), Value::Array(questions));
                }
                turns.push(Value::Object(turn));
            }
            "error" => {
                let raw = if message.content.is_empty() {
                    "The agent reported an error.".to_string()
                } else {
                    message.content.clone()
                };
                let mut turn = Map::new();
                turn.insert("id".into(), Value::String(id));
                turn.insert("kind".into(), Value::String("error".into()));
                turn.insert("role".into(), Value::String("assistant".into()));
                turn.insert("content".into(), Value::String(clip(&raw, TOOL_LIMIT).0));
                turn.insert("timestamp".into(), Value::String(timestamp.to_string()));
                turns.push(Value::Object(turn));
            }
            "task_notification" => {
                let summary = message.notice_summary.clone().unwrap_or_default();
                let status = message.notice_status.clone().unwrap_or_default();
                let mut turn = Map::new();
                turn.insert("id".into(), Value::String(id));
                turn.insert("kind".into(), Value::String("notice".into()));
                turn.insert("role".into(), Value::String("assistant".into()));
                turn.insert(
                    "content".into(),
                    Value::String(clip(&summary, TOOL_LIMIT).0),
                );
                turn.insert("timestamp".into(), Value::String(timestamp.to_string()));
                if !status.is_empty() {
                    turn.insert("noticeStatus".into(), Value::String(status));
                }
                turns.push(Value::Object(turn));
            }
            _ => {}
        }
    }
    turns
}

pub fn parse_iso_ms(value: &str) -> Option<i64> {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return None;
    }
    chrono::DateTime::parse_from_rfc3339(trimmed)
        .ok()
        .map(|dt| dt.timestamp_millis())
}

fn extract_text_content(content: &Value) -> (String, Vec<ToolImage>) {
    match content {
        Value::String(s) => (s.clone(), Vec::new()),
        Value::Array(blocks) => {
            let mut texts = Vec::new();
            let mut images = Vec::new();
            for block in blocks {
                let Some(obj) = block.as_object() else {
                    continue;
                };
                match obj.get("type").and_then(|v| v.as_str()) {
                    Some("text") => {
                        if let Some(t) = obj.get("text").and_then(|v| v.as_str()) {
                            texts.push(t.to_string());
                        }
                    }
                    Some("image") => {
                        if let Some(src) = obj.get("source").and_then(|v| v.as_object()) {
                            if src.get("type").and_then(|v| v.as_str()) == Some("base64") {
                                if let (Some(media), Some(data)) = (
                                    src.get("media_type").and_then(|v| v.as_str()),
                                    src.get("data").and_then(|v| v.as_str()),
                                ) {
                                    images.push(ToolImage {
                                        media_type: media.to_string(),
                                        data: data.to_string(),
                                    });
                                }
                            }
                        }
                    }
                    _ => {}
                }
            }
            (texts.join("\n"), images)
        }
        _ => (String::new(), Vec::new()),
    }
}

fn data_url_attachment(media_type: &str, data: &str) -> Value {
    json!({ "data": format!("data:{media_type};base64,{data}") })
}

fn parse_transcript_line(line: &str, fallback_id: &str) -> Option<Vec<NormalizedMessage>> {
    let trimmed = line.trim();
    if trimmed.is_empty() {
        return None;
    }
    let value: Value = serde_json::from_str(trimmed).ok()?;
    parse_transcript_value(&value, fallback_id)
}

fn parse_transcript_value(value: &Value, fallback_id: &str) -> Option<Vec<NormalizedMessage>> {
    let obj = value.as_object()?;
    let entry_type = obj.get("type").and_then(|v| v.as_str()).unwrap_or("");
    let timestamp = obj
        .get("timestamp")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_default();
    let base_id = obj
        .get("uuid")
        .or_else(|| obj.get("id"))
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_else(|| fallback_id.to_string());

    match entry_type {
        "user" => {
            let message = obj.get("message").and_then(|v| v.as_object())?;
            let content = message.get("content")?;
            let mut out = Vec::new();
            if let Some(blocks) = content.as_array() {
                let mut text_parts: Vec<String> = Vec::new();
                let mut images: Vec<Value> = Vec::new();
                for (index, block) in blocks.iter().enumerate() {
                    let Some(b) = block.as_object() else { continue };
                    match b.get("type").and_then(|v| v.as_str()) {
                        Some("tool_result") => {
                            let tool_use_id = b
                                .get("tool_use_id")
                                .and_then(|v| v.as_str())
                                .unwrap_or("")
                                .to_string();
                            let (text, imgs) =
                                extract_text_content(b.get("content").unwrap_or(&Value::Null));
                            let is_error =
                                b.get("is_error").and_then(|v| v.as_bool()).unwrap_or(false);
                            out.push(NormalizedMessage {
                                id: format!("{base_id}:tr:{index}"),
                                kind: "tool_result".into(),
                                role: "tool".into(),
                                content: text,
                                timestamp: timestamp.clone(),
                                tool_id: Some(tool_use_id),
                                tool_result: Some(ToolResult {
                                    content: String::new(),
                                    is_error,
                                    images: imgs,
                                }),
                                ..Default::default()
                            });
                        }
                        Some("text") => {
                            if let Some(t) = b.get("text").and_then(|v| v.as_str()) {
                                text_parts.push(t.to_string());
                            }
                        }
                        Some("image") => {
                            if let Some(src) = b.get("source").and_then(|v| v.as_object()) {
                                if src.get("type").and_then(|v| v.as_str()) == Some("base64") {
                                    if let (Some(media), Some(data)) = (
                                        src.get("media_type").and_then(|v| v.as_str()),
                                        src.get("data").and_then(|v| v.as_str()),
                                    ) {
                                        images.push(data_url_attachment(media, data));
                                    }
                                }
                            }
                        }
                        _ => {}
                    }
                }
                if !text_parts.is_empty() || !images.is_empty() || out.is_empty() {
                    let text = text_parts.join("\n");
                    // Local slash-command echoes carry command metadata.
                    let mut msg = NormalizedMessage {
                        id: base_id,
                        kind: "text".into(),
                        role: "user".into(),
                        content: text.clone(),
                        display_text: None,
                        timestamp: timestamp.clone(),
                        images,
                        ..Default::default()
                    };
                    if let Some(cmd) = parse_command_echo(&text) {
                        msg.command_name = Some(cmd.0);
                        msg.command_args = Some(cmd.1);
                        msg.is_local_command = true;
                    }
                    if !msg.content.trim().is_empty() || !msg.images.is_empty() {
                        out.insert(0, msg);
                    }
                }
            } else if let Some(text) = content.as_str() {
                let mut msg = NormalizedMessage {
                    id: base_id,
                    kind: "text".into(),
                    role: "user".into(),
                    content: text.to_string(),
                    timestamp: timestamp.clone(),
                    ..Default::default()
                };
                if let Some((name, args)) = parse_command_echo(text) {
                    if name.starts_with('/') {
                        msg.command_name = Some(name.clone());
                        msg.command_args = Some(args);
                        msg.is_local_command = true;
                        msg.kind = "local_command".into();
                    }
                }
                out.push(msg);
            }
            Some(out)
        }
        "assistant" => {
            let message = obj.get("message").and_then(|v| v.as_object())?;
            let content = message.get("content")?;
            let record_model = message
                .get("model")
                .and_then(|v| v.as_str())
                .map(|s| s.trim().to_string())
                .filter(|s| !s.is_empty() && !s.starts_with('<'));
            let mut out = Vec::new();
            if let Some(blocks) = content.as_array() {
                let mut index = 0usize;
                for block in blocks {
                    let Some(b) = block.as_object() else { continue };
                    match b.get("type").and_then(|v| v.as_str()) {
                        Some("text") => {
                            if let Some(text) = b.get("text").and_then(|v| v.as_str()) {
                                if text.trim().is_empty() {
                                    continue;
                                }
                                out.push(NormalizedMessage {
                                    id: format!("{base_id}:{index}"),
                                    kind: "text".into(),
                                    role: "assistant".into(),
                                    content: text.to_string(),
                                    timestamp: timestamp.clone(),
                                    model: record_model.clone(),
                                    ..Default::default()
                                });
                            }
                        }
                        Some("thinking") => {
                            if let Some(text) = b
                                .get("thinking")
                                .and_then(|v| v.as_str())
                                .or_else(|| b.get("text").and_then(|v| v.as_str()))
                            {
                                if text.trim().is_empty() {
                                    continue;
                                }
                                out.push(NormalizedMessage {
                                    id: format!("{base_id}:{index}"),
                                    kind: "thinking".into(),
                                    role: "assistant".into(),
                                    content: text.to_string(),
                                    timestamp: timestamp.clone(),
                                    ..Default::default()
                                });
                            }
                        }
                        Some("tool_use") => {
                            let tool_name = b
                                .get("name")
                                .and_then(|v| v.as_str())
                                .unwrap_or("Tool")
                                .to_string();
                            let tool_id =
                                b.get("id").and_then(|v| v.as_str()).map(|s| s.to_string());
                            let input = b.get("input").cloned().unwrap_or(Value::Null);
                            out.push(NormalizedMessage {
                                id: format!("{base_id}:{index}"),
                                kind: "tool_use".into(),
                                role: "assistant".into(),
                                content: String::new(),
                                timestamp: timestamp.clone(),
                                tool_name: Some(tool_name),
                                tool_input: Some(input),
                                tool_id,
                                model: record_model.clone(),
                                ..Default::default()
                            });
                        }
                        Some("image") => {
                            if let Some(src) = b.get("source").and_then(|v| v.as_object()) {
                                if let (Some(media), Some(data)) = (
                                    src.get("media_type").and_then(|v| v.as_str()),
                                    src.get("data").and_then(|v| v.as_str()),
                                ) {
                                    out.push(NormalizedMessage {
                                        id: format!("{base_id}:{index}"),
                                        kind: "text".into(),
                                        role: "assistant".into(),
                                        content: String::new(),
                                        timestamp: timestamp.clone(),
                                        images: vec![data_url_attachment(media, data)],
                                        ..Default::default()
                                    });
                                }
                            }
                        }
                        _ => {}
                    }
                    index += 1;
                }
            } else if let Some(text) = content.as_str() {
                if !text.trim().is_empty() {
                    out.push(NormalizedMessage {
                        id: base_id,
                        kind: "text".into(),
                        role: "assistant".into(),
                        content: text.to_string(),
                        timestamp: timestamp.clone(),
                        model: record_model.clone(),
                        ..Default::default()
                    });
                }
            }
            Some(out)
        }
        "system" => {
            let subtype = obj.get("subtype").and_then(|v| v.as_str()).unwrap_or("");
            if subtype == "task_notification" {
                let summary = obj
                    .get("summary")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                let status = obj
                    .get("status")
                    .and_then(|v| v.as_str())
                    .unwrap_or("")
                    .to_string();
                Some(vec![NormalizedMessage {
                    id: base_id,
                    kind: "task_notification".into(),
                    role: "assistant".into(),
                    content: summary.clone(),
                    timestamp,
                    notice_summary: Some(summary),
                    notice_status: Some(status),
                    ..Default::default()
                }])
            } else {
                None
            }
        }
        _ => None,
    }
}

fn parse_command_echo(text: &str) -> Option<(String, String)> {
    // `<command-name>/model</command-name>\n<command-args>opus</command-args>`
    let start = text.find("<command-name>")? + "<command-name>".len();
    let end = text[start..].find("</command-name>")? + start;
    let name = text[start..end].trim().to_string();
    let args = if let Some(a_start) = text.find("<command-args>") {
        let a_start = a_start + "<command-args>".len();
        if let Some(a_end) = text[a_start..].find("</command-args>") {
            text[a_start..a_start + a_end].trim().to_string()
        } else {
            String::new()
        }
    } else {
        String::new()
    };
    Some((name, args))
}

fn merge_tool_results(messages: Vec<NormalizedMessage>) -> Vec<NormalizedMessage> {
    let mut result_positions: HashMap<String, usize> = HashMap::new();
    let mut merged: Vec<NormalizedMessage> = Vec::with_capacity(messages.len());
    for message in messages {
        if message.kind == "tool_result" {
            if let Some(tool_id) = &message.tool_id {
                if let Some(pos) = result_positions.get(tool_id).copied() {
                    let (content, is_error, images) = match &message.tool_result {
                        Some(tr) => (message.content.clone(), tr.is_error, tr.images.clone()),
                        None => (message.content.clone(), false, Vec::new()),
                    };
                    if let Some(target) = merged.get_mut(pos) {
                        match &mut target.tool_result {
                            Some(existing) => {
                                if !content.is_empty() {
                                    if !existing.content.is_empty() {
                                        existing.content.push('\n');
                                    }
                                    existing.content.push_str(&content);
                                }
                                existing.is_error = existing.is_error || is_error;
                                existing.images.extend(images);
                            }
                            None => {
                                target.tool_result = Some(ToolResult {
                                    content,
                                    is_error,
                                    images,
                                });
                            }
                        }
                    }
                    continue;
                }
                // Orphan tool result: keep as a tool card with no matching use.
                let mut orphan = message.clone();
                orphan.kind = "text".into();
                let (content, _) = match &message.tool_result {
                    Some(tr) => (message.content.clone(), tr.is_error),
                    None => (message.content.clone(), false),
                };
                orphan.content = content;
                orphan.role = "tool".into();
                if orphan.content.trim().is_empty() {
                    continue;
                }
                merged.push(orphan);
                continue;
            }
        }
        if message.kind == "tool_use" {
            if let Some(tool_id) = &message.tool_id {
                result_positions.insert(tool_id.clone(), merged.len());
            }
        }
        merged.push(message);
    }
    merged
}

/// Parses a Claude Code JSONL transcript file into normalized messages.
pub fn read_claude_transcript(path: &Path) -> Vec<NormalizedMessage> {
    let Ok(file) = fs::File::open(path) else {
        return Vec::new();
    };
    read_claude_file(file)
}

pub fn read_claude_file(file: fs::File) -> Vec<NormalizedMessage> {
    read_claude_session(file, "").0
}

#[derive(Default)]
pub struct ClaudeState {
    #[cfg(windows)]
    pub finished: std::collections::HashSet<String>,
    pub goal: Value,
    pub effort: Option<String>,
    pending_setting: Option<(String, String, String)>,
    pub setting_receipt: Value,
    model_receipt: Value,
}
impl ClaudeState {
    fn observe(&mut self, row: &Value, id: &str) {
        if row["sessionId"] != id || row["isSidechain"] == true {
            return;
        }
        let a = &row["attachment"];
        if row["type"] == "attachment" && a["type"] == "goal_status" && a["met"].is_boolean() {
            let (Some(condition), Some(event), Some(at)) = (
                a["condition"].as_str(),
                row["uuid"].as_str(),
                row["timestamp"]
                    .as_str()
                    .and_then(|v| chrono::DateTime::parse_from_rfc3339(v).ok()),
            ) else {
                return;
            };
            let now = at.timestamp_millis();
            let start = if self.goal["objective"] == condition && self.goal["status"] == "active" {
                self.goal["start"].as_i64().unwrap_or(now)
            } else {
                now
            };
            self.goal = json!({"objective":condition,"event":event,"start":start,"at":now,"status":if a["met"]==true {"complete"}else{"active"}});
        }
        if row["type"] == "system"
            && row["commandRun"]["command"] == "goal"
            && row["commandRun"]["args"] == "clear"
            && self.goal["status"] == "complete"
        {
            self.goal["status"] = json!("cleared");
        }
        if row["type"] == "user" || row["type"] == "system" {
            let text = row["message"]["content"]
                .as_str()
                .or_else(|| row["content"].as_str())
                .unwrap_or_default();
            if let Some((name, value)) = parse_command_echo(text) {
                self.pending_setting = row["uuid"]
                    .as_str()
                    .filter(|_| matches!(name.as_str(), "/model" | "/effort"))
                    .map(|uuid| (uuid.to_owned(), name, value));
            } else if let Some((parent, name, value)) = self.pending_setting.take() {
                // Windows CLI 使用 ANSI 标注显示名。会话内原命令的父子事件才是成功回执。
                if row["parentUuid"] == parent
                    && row["uuid"].is_string()
                    && ((name == "/model"
                        && crate::tmux::is_claude_model_value(&value)
                        && text.starts_with("<local-command-stdout>Set model to "))
                        || (name == "/effort"
                            && matches!(
                                value.as_str(),
                                "low" | "medium" | "high" | "xhigh" | "max" | "ultra" | "auto"
                            )
                            && text
                                .strip_prefix("<local-command-stdout>Set effort level to ")
                                .and_then(|s| s.split([' ', ':', '<']).next())
                                == Some(&value)
                            && !text.contains("Effort isn't used")))
                {
                    self.setting_receipt =
                        json!({"event":row["uuid"],"command":format!("{name} {value}")});
                    if name == "/model" {
                        self.model_receipt = self.setting_receipt.clone();
                    }
                }
            }
            if let Some(level) = text
                .strip_prefix("<local-command-stdout>Set effort level to ")
                .and_then(|s| s.split([' ', ':', '<']).next())
            {
                if matches!(
                    level,
                    "low" | "medium" | "high" | "xhigh" | "max" | "ultra" | "auto"
                ) && !text.contains("Effort isn't used")
                {
                    self.effort = Some(level.to_string());
                }
            }
        }
    }
}
pub fn apply_claude_state(meta: &mut Value, observed: ClaudeState) {
    meta["settingReceipt"] = observed.setting_receipt;
    meta["modelReceipt"] = observed.model_receipt;
    if let Some(effort) = observed.effort {
        meta["effort"] = json!(effort);
    }
    let mut goal = observed.goal;
    if !goal.is_null() {
        let end = if goal["status"] == "active" {
            crate::util::now_ms()
        } else {
            goal["at"].as_i64().unwrap_or_default()
        };
        let elapsed = (end - goal["start"].as_i64().unwrap_or(end)).max(0) / 1000;
        goal["timeUsedSeconds"] = json!(elapsed);
        let saved = &meta["goalControl"];
        if saved["event"] == goal["event"] {
            if saved["status"] == "deleted" {
                goal = Value::Null;
            } else if saved["status"] == "paused" {
                goal["status"] = json!("paused");
            }
        }
    }
    meta["goal"] = goal;
}

fn active_claude_model(messages: &[crate::transcript::NormalizedMessage]) -> Option<&str> {
    messages.iter().rev().find_map(|m| {
        if m.role == "user" {
            let stdout = m
                .content
                .strip_prefix("<local-command-stdout>Set model to ")?;
            let model = stdout
                .trim_start_matches('`')
                .split(['`', ' ', '<', '\n'])
                .next()?;
            return crate::tmux::is_claude_model_value(model).then_some(model);
        }
        m.model
            .as_deref()
            .filter(|id| !id.trim().is_empty() && !id.starts_with('<'))
    })
}

#[test]
fn model_switch_takes_effect_before_next_response() {
    use crate::transcript::NormalizedMessage;
    let answer = |id: &str| NormalizedMessage {
        role: "assistant".into(),
        model: Some(id.into()),
        ..Default::default()
    };
    let mut rows = vec![answer("previous"), NormalizedMessage {
        role:"user".into(), content:"<local-command-stdout>Set model to `gateway/model` and saved as your default for new sessions</local-command-stdout>".into(),
        ..Default::default()
    }];
    assert_eq!(active_claude_model(&rows), Some("gateway/model"));
    rows.push(answer("actual"));
    assert_eq!(active_claude_model(&rows), Some("actual"));
}

pub fn dedicated_history(
    meta: &Value,
    messages: &[NormalizedMessage],
    id: &str,
    before: Option<&str>,
) -> Result<Value, AppError> {
    let cwd = meta["cwd"]
        .as_str()
        .ok_or_else(|| AppError::bare(404, "Session unavailable"))?;
    let receipt = &meta["modelReceipt"];
    let last_model = receipt["command"]
        .as_str()
        .and_then(|v| v.strip_prefix("/model "))
        .filter(|_| {
            messages
                .iter()
                .rev()
                .find(|row| row.model.is_some() || row.id == receipt["event"])
                .is_some_and(|row| row.id == receipt["event"])
        });
    let observed_model = last_model.or_else(|| active_claude_model(messages));
    let model = observed_model.map(str::to_owned).or_else(|| {
        meta["model"]
            .as_str()
            .filter(|m| !m.is_empty())
            .map(str::to_owned)
    });
    let page = crate::transcript::slice_history_page(messages, 100, before);
    let (messages, has_more, total, cursor_lost) = crate::transcript::history_page_json(&page);
    Ok(
        json!({"settingReceipt":meta["settingReceipt"],"goal":meta["goal"],"session":{"id":id,"title":meta["title"],"provider":"claude","model":model,"effort":meta["effort"],"cwd":cwd},"messages":messages,"hasMore":has_more,"total":total,"cursorLost":cursor_lost}),
    )
}

pub fn read_claude_session(mut file: fs::File, id: &str) -> (Vec<NormalizedMessage>, ClaudeState) {
    let mut state = ClaudeState::default();
    let size = file.metadata().map(|m| m.len()).unwrap_or(0);
    // Bound memory on very large transcripts: read the last 32 MiB.
    const MAX_BYTES: u64 = 32 * 1024 * 1024;
    let mut buf = Vec::new();
    if size > MAX_BYTES {
        let _ = file.seek(SeekFrom::End(-(MAX_BYTES as i64)));
        let _ = file.read_to_end(&mut buf);
        if let Some(pos) = buf.iter().position(|b| *b == b'\n') {
            buf.drain(..=pos);
        }
    } else {
        let _ = file.read_to_end(&mut buf);
    }
    let text = String::from_utf8_lossy(&buf);
    let mut raw: Vec<NormalizedMessage> = Vec::new();
    for (index, line) in text.lines().enumerate() {
        if !id.is_empty()
            && (line.contains("goal_status")
                || line.contains("commandRun")
                || line.contains("<command-name>")
                || line.contains("Set model to ")
                || line.contains("Set effort level to "))
        {
            if let Ok(row) = serde_json::from_str(line) {
                state.observe(&row, id);
            }
        }
        if let Some(mut messages) = parse_transcript_line(line, &format!("line-{index}")) {
            raw.append(&mut messages);
        }
    }
    (merge_tool_results(raw), state)
}

/// Windows 仅呈现通过会话和启动目录双重校验的主线程记录。
#[cfg(windows)]
pub fn verified_claude_session(
    mut file: fs::File,
    id: &str,
    cwd: &str,
) -> Option<(Vec<NormalizedMessage>, ClaudeState)> {
    const HISTORY_BYTES: u64 = 32 * 1024 * 1024;
    let size = file.metadata().ok()?.len();
    let start = size.saturating_sub(HISTORY_BYTES);
    file.seek(SeekFrom::Start(start)).ok()?;
    let mut buf = Vec::new();
    file.take(size - start).read_to_end(&mut buf).ok()?;
    let mut state = ClaudeState::default();
    let mut messages = Vec::new();
    let mut verified = false;
    let mut lines = buf.split_inclusive(|c| *c == b'\n');
    if start > 0 {
        lines.next();
    }
    for line in lines {
        if !line.ends_with(b"\n") {
            break;
        }
        if line.iter().all(u8::is_ascii_whitespace) {
            continue;
        }
        let row: Value = serde_json::from_slice(line).ok()?;
        if row["isSidechain"] == true {
            continue;
        }
        if !matches!(
            row["type"].as_str(),
            Some("user" | "assistant" | "attachment" | "system")
        ) {
            continue;
        }
        if row["sessionId"] != id
            || row["cwd"]
                .as_str()
                .is_none_or(|path| !path.eq_ignore_ascii_case(cwd))
        {
            return None;
        }
        let uuid = row["uuid"].as_str().filter(|s| !s.is_empty())?;
        verified = true;
        if row["type"] == "assistant"
            && row["isApiErrorMessage"] != true
            && matches!(
                row["message"]["stop_reason"].as_str(),
                Some("end_turn" | "stop_sequence" | "max_tokens")
            )
        {
            let key = row["message"]["id"]
                .as_str()
                .filter(|s| !s.is_empty())
                .unwrap_or(uuid);
            if key.len() <= 256 {
                state.finished.insert(key.to_owned());
            }
        }
        state.observe(&row, id);
        if let Some(mut turns) = parse_transcript_value(&row, uuid) {
            messages.append(&mut turns);
        }
    }
    verified.then(|| (merge_tool_results(messages), state))
}

/// Loads normalized Claude messages from the persisted session record path.
pub fn load_session_messages(jsonl_path: &str) -> Vec<NormalizedMessage> {
    if jsonl_path.is_empty() {
        return Vec::new();
    }
    read_claude_transcript(Path::new(jsonl_path))
}

pub struct HistoryPage {
    pub messages: Vec<NormalizedMessage>,
    pub has_more: bool,
    pub total: usize,
    pub cursor_lost: bool,
}

pub fn slice_history_page(
    messages: &[NormalizedMessage],
    limit: usize,
    before: Option<&str>,
) -> HistoryPage {
    let total = messages.len();
    let mut end = total;
    if let Some(before) = before {
        match messages.iter().position(|m| m.id == before) {
            Some(index) => end = index,
            None => {
                return HistoryPage {
                    messages: Vec::new(),
                    has_more: false,
                    total,
                    cursor_lost: true,
                }
            }
        }
    }
    let start = end.saturating_sub(limit);
    HistoryPage {
        messages: messages[start..end].to_vec(),
        has_more: start > 0,
        total,
        cursor_lost: false,
    }
}

/// Builds the history page JSON object (messages already converted to mobile turns).
pub fn history_page_json(page: &HistoryPage) -> (Vec<Value>, bool, usize, bool) {
    (
        to_mobile_turns(&page.messages),
        page.has_more,
        page.total,
        page.cursor_lost,
    )
}

pub fn message_attachments(messages: &[NormalizedMessage], message_id: &str) -> Vec<Value> {
    match messages.iter().find(|m| m.id == message_id) {
        Some(msg) => msg.images.clone(),
        None => Vec::new(),
    }
}

pub fn tool_result_images(messages: &[NormalizedMessage], tool_id: &str) -> Vec<ToolImage> {
    match messages
        .iter()
        .find(|m| m.tool_id.as_deref() == Some(tool_id) && m.kind == "tool_use")
    {
        Some(msg) => msg
            .tool_result
            .as_ref()
            .map(|r| r.images.clone())
            .unwrap_or_default(),
        None => Vec::new(),
    }
}

// ---------------------------------------------------------------------------
// Raster image helpers
// ---------------------------------------------------------------------------

pub fn sniff_raster_media_type(bytes: &[u8]) -> Option<&'static str> {
    if bytes.len() >= 8 && bytes[..8] == [0x89, 0x50, 0x4E, 0x47, 0x0D, 0x0A, 0x1A, 0x0A] {
        return Some("image/png");
    }
    if bytes.len() >= 3 && bytes[0] == 0xFF && bytes[1] == 0xD8 && bytes[2] == 0xFF {
        return Some("image/jpeg");
    }
    if bytes.len() >= 6 && (&bytes[..6] == b"GIF87a" || &bytes[..6] == b"GIF89a") {
        return Some("image/gif");
    }
    if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        return Some("image/webp");
    }
    None
}

pub fn decode_tool_image(media_type: &str, data: &str) -> Option<Vec<u8>> {
    if !matches!(
        media_type,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    ) {
        return None;
    }
    let compact: String = data.chars().filter(|c| !c.is_whitespace()).collect();
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(compact.as_bytes())
        .ok()?;
    if bytes.is_empty() || bytes.len() > 20 * 1024 * 1024 {
        return None;
    }
    let sniffed = sniff_raster_media_type(&bytes)?;
    if sniffed != media_type {
        return None;
    }
    Some(bytes)
}

pub fn tool_image_from_data_url(data_url: &str) -> Option<(String, String)> {
    let rest = data_url.strip_prefix("data:")?;
    let comma = rest.find(',')?;
    let meta = &rest[..comma];
    let payload = &rest[comma + 1..];
    let media = meta.strip_suffix(";base64")?;
    if !matches!(
        media,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    ) {
        return None;
    }
    Some((media.to_string(), payload.to_string()))
}

pub fn infer_renderable_user_image_media_type(data_url: &str) -> Option<String> {
    let (media, payload) = tool_image_from_data_url(data_url)?;
    let bytes = decode_tool_image(&media, &payload)?;
    if bytes.is_empty() {
        None
    } else {
        Some(media)
    }
}

pub fn read_user_turn_image(attachment: Option<&Value>) -> Option<(String, Vec<u8>)> {
    let data_url = attachment?.get("data")?.as_str()?;
    let (media, payload) = tool_image_from_data_url(data_url)?;
    let bytes = decode_tool_image(&media, &payload)?;
    Some((media, bytes))
}

#[derive(Debug, Clone)]
pub struct ValidatedUploadImage {
    pub bytes: Vec<u8>,
    pub extension: &'static str,
}

fn extension_for(media: &str) -> Option<&'static str> {
    match media {
        "image/png" => Some("png"),
        "image/jpeg" => Some("jpg"),
        "image/gif" => Some("gif"),
        "image/webp" => Some("webp"),
        _ => None,
    }
}

/// Validates user-supplied base64 raster images in memory before disk writes.
pub fn validate_incoming_images(
    raw: Option<&Value>,
) -> Result<Vec<ValidatedUploadImage>, AppError> {
    let Some(raw) = raw else {
        return Ok(Vec::new());
    };
    if raw.is_null() {
        return Ok(Vec::new());
    }
    let Some(items) = raw.as_array() else {
        return Err(AppError::new(
            400,
            "INVALID_IMAGE_PAYLOAD",
            "images must be an array.",
        ));
    };
    if items.len() > MAX_SEND_IMAGES {
        return Err(AppError::new(
            400,
            "TOO_MANY_IMAGES",
            format!("At most {MAX_SEND_IMAGES} images may be sent at once."),
        ));
    }
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        let Some(obj) = item.as_object() else {
            return Err(AppError::new(
                400,
                "INVALID_IMAGE_PAYLOAD",
                "Invalid image attachment.",
            ));
        };
        let (Some(media_type), Some(data)) = (
            obj.get("mediaType").and_then(|v| v.as_str()),
            obj.get("data").and_then(|v| v.as_str()),
        ) else {
            return Err(AppError::new(
                400,
                "INVALID_IMAGE_PAYLOAD",
                "Each image requires mediaType and base64 data.",
            ));
        };
        let compact: String = data.chars().filter(|c| !c.is_whitespace()).collect();
        let max_len = 4 * MAX_SEND_IMAGE_BYTES.div_ceil(3);
        let valid_b64 = compact.len() <= max_len
            && compact.len() % 4 != 1
            && !(compact.contains('=') && compact.len() % 4 != 0)
            && compact
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '+' || c == '/' || c == '=');
        if !valid_b64 {
            return Err(AppError::new(
                400,
                "INVALID_IMAGE_PAYLOAD",
                "Invalid or oversized image data.",
            ));
        }
        let Some(bytes) = decode_tool_image(media_type, &compact) else {
            return Err(AppError::new(
                400,
                "INVALID_IMAGE_PAYLOAD",
                "Unsupported, corrupted, or oversized raster image.",
            ));
        };
        if bytes.is_empty() || bytes.len() > MAX_SEND_IMAGE_BYTES {
            return Err(AppError::new(
                400,
                "INVALID_IMAGE_PAYLOAD",
                "Unsupported, corrupted, or oversized raster image.",
            ));
        }
        let Some(extension) = extension_for(media_type) else {
            return Err(AppError::new(
                400,
                "INVALID_IMAGE_PAYLOAD",
                "Unsupported image media type.",
            ));
        };
        out.push(ValidatedUploadImage { bytes, extension });
    }
    Ok(out)
}

pub fn default_upload_root() -> PathBuf {
    std::env::temp_dir().join("jmux-uploads")
}

fn set_mode(path: &Path, mode: u32) {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(path, fs::Permissions::from_mode(mode));
    }
    #[cfg(not(unix))]
    let _ = (path, mode);
}

/// Writes validated raster images into an isolated 0700 directory with 0600 files.
pub fn persist_validated_images(
    session_id: &str,
    images: &[ValidatedUploadImage],
) -> Result<Vec<String>, AppError> {
    if images.is_empty() {
        return Ok(Vec::new());
    }
    let root = default_upload_root();
    fs::create_dir_all(&root)
        .map_err(|_| AppError::new(500, "UPLOAD_FAILED", "Could not stage images."))?;
    set_mode(&root, 0o700);
    let hash = Sha256::digest(session_id.as_bytes());
    let session_hash: String = hash.iter().take(12).map(|b| format!("{b:02x}")).collect();
    let bucket = root.join(session_hash);
    fs::create_dir_all(&bucket)
        .map_err(|_| AppError::new(500, "UPLOAD_FAILED", "Could not stage images."))?;
    set_mode(&bucket, 0o700);
    let now = now_ms();
    let mut written = Vec::new();
    for image in images {
        let mut rand = [0u8; 8];
        rand.copy_from_slice(&random_bytes(8));
        let suffix: String = rand.iter().map(|b| format!("{b:02x}")).collect();
        let path = bucket.join(format!("{now}-{suffix}.{}", image.extension));
        let write_result = (|| -> std::io::Result<()> {
            #[cfg(unix)]
            {
                use std::os::unix::fs::OpenOptionsExt;
                let mut file = fs::OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&path)?;
                use std::io::Write;
                file.write_all(&image.bytes)?;
                Ok(())
            }
            #[cfg(not(unix))]
            {
                fs::write(&path, &image.bytes)
            }
        })();
        if let Err(_e) = write_result {
            for p in &written {
                let _ = fs::remove_file(p);
            }
            return Err(AppError::new(
                500,
                "UPLOAD_FAILED",
                "Could not stage images.",
            ));
        }
        written.push(path.to_string_lossy().to_string());
    }
    prune_expired_uploads(&root, now);
    Ok(written)
}

pub fn prune_expired_uploads(root: &Path, now: i64) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    for bucket in entries.flatten() {
        let Ok(meta) = fs::symlink_metadata(bucket.path()) else {
            continue;
        };
        if !meta.is_dir() || meta.file_type().is_symlink() {
            continue;
        }
        let Ok(files) = fs::read_dir(bucket.path()) else {
            continue;
        };
        let mut remaining = 0;
        for file in files.flatten() {
            let path = file.path();
            let Ok(stat) = fs::symlink_metadata(&path) else {
                continue;
            };
            let modified_ms = stat
                .modified()
                .ok()
                .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                .map(|d| d.as_millis() as i64)
                .unwrap_or(0);
            if now - modified_ms > UPLOAD_TTL_MS {
                let _ = fs::remove_file(&path);
            } else {
                remaining += 1;
            }
        }
        if remaining == 0 {
            let _ = fs::remove_dir(bucket.path());
        }
    }
}

// ---------------------------------------------------------------------------
// Workspace files
// ---------------------------------------------------------------------------

#[cfg(not(windows))]
use crate::workspace::{entries as workspace_entries, open_child as workspace_child};
#[cfg(not(windows))]
type WorkspaceDirectory = std::fs::File;
#[cfg(windows)]
use crate::workspace::windows::{
    workspace_child, workspace_entries, Directory as WorkspaceDirectory,
};

fn valid_name(name: &str) -> bool {
    !name.is_empty() && name != "." && name != ".." && !name.chars().any(|c| c.is_control())
}

pub fn list_workspace_files(
    root: Option<&str>,
    expected_root: Option<&str>,
    directory: Option<&str>,
    page: Option<i64>,
) -> Result<Value, AppError> {
    let root_value = root.unwrap_or("");
    let expected = expected_root.unwrap_or("");
    if root_value.is_empty() || !Path::new(root_value).is_absolute() || root_value != expected {
        return Err(AppError::new(
            409,
            "WORKSPACE_UNAVAILABLE",
            "Workspace changed or unavailable.",
        ));
    }
    let page = match page {
        None => 0i64,
        Some(p) if p >= 0 => p,
        Some(_) => {
            return Err(AppError::new(
                400,
                "INVALID_DIRECTORY",
                "Invalid directory request.",
            ))
        }
    };
    let directory = match directory {
        Some(d) if d.len() <= 4096 => d,
        _ => {
            return Err(AppError::new(
                400,
                "INVALID_DIRECTORY",
                "Invalid directory request.",
            ))
        }
    };
    let parts: Vec<&str> = if directory.is_empty() {
        Vec::new()
    } else {
        directory.split('/').collect()
    };
    if !parts.iter().all(|p| valid_name(p)) {
        return Err(AppError::new(
            400,
            "INVALID_DIRECTORY",
            "Invalid directory.",
        ));
    }
    #[cfg(not(windows))]
    let pinned = crate::workspace::open(&Path::new(root_value).join(directory), true)?;
    #[cfg(windows)]
    let pinned = crate::workspace::windows::browse_directory(root_value, directory)?;
    let mut items: Vec<(bool, String, u64)> = Vec::new();
    let entries = workspace_entries(&pinned)
        .map_err(|_| AppError::new(404, "DIRECTORY_UNAVAILABLE", "Directory unavailable."))?;
    for entry in entries.flatten() {
        let name = entry.file_name().to_string_lossy().to_string();
        if name != ".env" && !crate::workspace::allowed(&name) {
            continue;
        }
        let Ok(file_type) = entry.file_type() else {
            continue;
        };
        #[cfg(windows)]
        if !crate::workspace::windows::visible_entry(&entry, &name, file_type.is_dir()) {
            continue;
        }
        if file_type.is_dir() && name != ".env" {
            items.push((true, name, 0));
        } else if file_type.is_file() {
            let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
            items.push((false, name, size));
        }
    }
    items.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    let page_size = 80usize;
    let start = (page as usize).saturating_mul(page_size);
    let mut out_entries = Vec::new();
    if start < items.len() {
        for (is_dir, name, size) in items.iter().skip(start).take(page_size) {
            if *is_dir {
                out_entries.push(json!({ "name": name, "kind": "directory" }));
            } else {
                out_entries.push(json!({ "name": name, "kind": "file", "size": size }));
            }
        }
    }
    Ok(json!({ "entries": out_entries, "hasMore": start.saturating_add(page_size) < items.len() }))
}

/// Rank exact names before prefixes, substrings and ordered subsequences.
fn name_rank(name: &str, needle: &str) -> Option<u8> {
    let lower = name.to_lowercase();
    if lower == needle {
        Some(0)
    } else if lower.starts_with(needle) {
        Some(1)
    } else if lower.contains(needle) {
        Some(2)
    } else {
        let mut chars = lower.chars();
        needle
            .chars()
            .all(|wanted| chars.any(|c| c == wanted))
            .then_some(3)
    }
}

struct Search<'a> {
    needle: &'a str,
    remaining: usize,
    results: Vec<(u8, usize, bool, String)>,
}
impl Search<'_> {
    fn visit(&mut self, dir: &WorkspaceDirectory, prefix: &str, depth: usize) {
        let Ok(entries) = workspace_entries(dir) else {
            return;
        };
        let mut children = Vec::new();
        for entry in entries.flatten().take(self.remaining) {
            self.remaining -= 1;
            let Ok(name) = entry.file_name().into_string() else {
                continue;
            };
            if !crate::workspace::allowed(&name) {
                continue;
            }
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            #[cfg(windows)]
            if !crate::workspace::windows::visible_entry(&entry, &name, kind.is_dir()) {
                continue;
            }
            if !kind.is_dir() && !kind.is_file() {
                continue;
            }
            if let Some(rank) = name_rank(&name, self.needle) {
                self.results
                    .push((rank, depth, !kind.is_dir(), format!("{prefix}{name}")));
            }
            // Generated trees remain directly browsable, but don't starve source matches.
            if kind.is_dir()
                && depth < 24
                && !matches!(
                    name.as_str(),
                    ".git"
                        | "node_modules"
                        | "target"
                        | ".cache"
                        | ".venv"
                        | "__pycache__"
                        | "dist"
                        | "build"
                )
            {
                children.push((name.starts_with('.'), name));
            }
        }
        children.sort();
        for (_, name) in children {
            if self.remaining == 0 {
                break;
            }
            if let Ok(child) = workspace_child(dir, &name) {
                self.visit(&child, &format!("{prefix}{name}/"), depth + 1);
            }
        }
    }
}

pub fn search_workspace_files(
    root: &str,
    directory: &str,
    query: &str,
    limit: usize,
) -> Result<Value, AppError> {
    if !Path::new(root).is_absolute()
        || directory.len() > 4096
        || limit == 0
        || query.len() > 255
        || !crate::workspace::allowed(query)
        || query.contains('/')
        || (!directory.is_empty() && !directory.split('/').all(crate::workspace::allowed))
    {
        return Err(AppError::new(
            400,
            "INVALID_DIRECTORY",
            "Invalid search request.",
        ));
    }
    #[cfg(not(windows))]
    let dir = crate::workspace::open(&Path::new(root).join(directory), true)?;
    #[cfg(windows)]
    let dir = crate::workspace::windows::browse_directory(root, directory)?;
    let mut search = Search {
        needle: &query.to_lowercase(),
        remaining: 30000,
        results: Vec::new(),
    };
    search.visit(&dir, "", 0);
    search.results.sort_unstable();
    let truncated = search.remaining == 0 || search.results.len() > limit;
    let entries: Vec<_> = search
        .results
        .into_iter()
        .take(limit)
        .map(|(_, _, file, path)| {
            let name = path.rsplit('/').next().unwrap_or(&path);
            json!({"name":name,"path":path,"kind":if file {"file"} else {"directory"}})
        })
        .collect();
    Ok(json!({"entries":entries,"hasMore":false,"truncated":truncated}))
}

pub async fn search_files(directory: &str, query: &str) -> Result<Value, AppError> {
    search_under("/", directory, query).await
}

pub async fn search_under(root: &str, directory: &str, query: &str) -> Result<Value, AppError> {
    let root = root.to_owned();
    static SLOTS: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(4);
    let busy = || AppError::bare(503, "Search busy");
    let slot = SLOTS.try_acquire().map_err(|_| busy())?;
    let (dir, query) = (directory.to_owned(), query.to_owned());
    tokio::task::spawn_blocking(move || {
        let _slot = slot;
        search_workspace_files(&root, &dir, &query, 100)
    })
    .await
    .map_err(|_| busy())?
}

// ---------------------------------------------------------------------------
// Skill discovery
// ---------------------------------------------------------------------------

fn parse_skill_frontmatter(text: &str) -> (String, String) {
    let mut name = String::new();
    let mut description = String::new();
    let trimmed = text.trim_start();
    if let Some(rest) = trimmed.strip_prefix("---") {
        if let Some(end) = rest.find("\n---") {
            let fm = &rest[..end];
            for line in fm.lines() {
                let line = line.trim();
                if let Some(v) = line.strip_prefix("name:") {
                    name = v.trim().trim_matches('"').trim_matches('\'').to_string();
                } else if let Some(v) = line.strip_prefix("description:") {
                    description = v.trim().trim_matches('"').trim_matches('\'').to_string();
                }
            }
        }
    }
    (name, description)
}

#[cfg(not(windows))]
fn collect_skills_from_dir(root: &Path, scope: &str, out: &mut Vec<Value>) {
    let Ok(entries) = fs::read_dir(root) else {
        return;
    };
    let mut dirs: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
    dirs.sort();
    for dir in dirs {
        let file = if dir.is_dir() {
            dir.join("SKILL.md")
        } else if dir.extension().and_then(|e| e.to_str()) == Some("md") {
            dir.clone()
        } else {
            continue;
        };
        let Ok(text) = fs::read_to_string(&file) else {
            continue;
        };
        let (name, description) = parse_skill_frontmatter(&text);
        let fallback = file
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("skill")
            .to_string();
        let id = format!(
            "{scope}:{}",
            dir.file_name().unwrap_or_default().to_string_lossy()
        );
        out.push(json!({
            "id": id,
            "name": if name.is_empty() { fallback } else { name },
            "description": description,
            "scope": scope,
            "trigger": "/",
        }));
    }
}

#[cfg(windows)]
fn collect_skills_from_dir(root: &Path, scope: &str, out: &mut Vec<Value>) {
    for (entry, text) in
        crate::workspace::windows::skill_metadata(root, 200usize.saturating_sub(out.len()))
    {
        let (name, description) = parse_skill_frontmatter(&text);
        let fallback = entry.strip_suffix(".md").unwrap_or(&entry);
        let name = if name.is_empty() { fallback } else { &name };
        if !name.is_empty()
            && name.len() <= 256
            && name
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || b"._:-".contains(&c))
        {
            out.push(json!({"id":format!("{scope}:{entry}"),"name":name,"description":description,"scope":scope,"trigger":"/"}));
        }
    }
}

pub fn discover_session_skills(project_path: Option<&str>) -> Vec<Value> {
    let mut skills = Vec::new();
    if let Some(project) = project_path {
        if Path::new(project).is_absolute() {
            collect_skills_from_dir(
                &Path::new(project).join(".claude").join("skills"),
                "project",
                &mut skills,
            );
            collect_skills_from_dir(
                &Path::new(project).join(".claude").join("commands"),
                "project",
                &mut skills,
            );
        }
    }
    {
        let base = std::env::var_os("CLAUDE_CONFIG_DIR")
            .filter(|s| !s.is_empty())
            .map(PathBuf::from)
            .unwrap_or_else(|| crate::config::home_dir().join(".claude"));
        collect_skills_from_dir(&base.join("skills"), "user", &mut skills);
        collect_skills_from_dir(&base.join("commands"), "user", &mut skills);
    }
    skills.truncate(200);
    skills
}
