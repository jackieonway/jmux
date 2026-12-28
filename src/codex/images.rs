//! Derive references and resolve them from the same trusted item, never a request path.
use super::runtime::Runtime;
use crate::{transcript::*, uploads, workspace};
use pulldown_cmark::{Event, Parser, Tag};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Read},
    path::Path,
};
const MAX: u64 = 20 << 20;
type Ref<'a> = (&'static str, usize, std::borrow::Cow<'a, str>);
fn sources(item: &Value) -> Vec<Ref<'_>> {
    let mut out = vec![];
    match item["type"].as_str().unwrap_or_default() {
        "userMessage" => {
            for (i, p) in item["content"]
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| p["type"] == "image" || p["type"] == "localImage")
                .enumerate()
            {
                let value = if p["type"] == "image" {
                    p["url"].as_str().filter(|s| s.starts_with("data:image/"))
                } else {
                    p["path"].as_str()
                };
                if let Some(v) = value {
                    out.push(("user", i, v.into()))
                } else if p["type"] == "image" {
                    out.push(("user-recorded", i, "".into()))
                }
            }
        }
        "agentMessage" => {
            let text = item["text"].as_str().unwrap_or_default();
            let end = text.char_indices().nth(12000).map_or(text.len(), |p| p.0);
            for (e, r) in Parser::new(&text[..end]).into_offset_iter() {
                if let Event::Start(Tag::Image { dest_url, .. }) = e {
                    if dest_url.is_empty()
                        || (dest_url.contains(':')
                            && !(cfg!(windows) && Path::new(dest_url.as_ref()).is_absolute()))
                        || dest_url.starts_with("//")
                    {
                        continue;
                    }
                    let offset = text[..r.start].encode_utf16().count();
                    if offset < 12000 {
                        out.push(("markdown", offset, dest_url.into_string().into()))
                    }
                }
            }
        }
        "imageView" => out.push(("recorded", 0, "".into())),
        "imageGeneration" => {
            if let Some(v) = item["result"]
                .as_str()
                .filter(|s| s.starts_with("data:image/"))
                .or(item["savedPath"].as_str())
            {
                out.push(("tool", 0, v.into()))
            }
        }
        "functionCallOutput" | "mcpToolCall" => {
            let parts = if item["type"] == "mcpToolCall" {
                &item["result"]["content"]
            } else {
                &item["output"]
            };
            for (i, p) in parts
                .as_array()
                .into_iter()
                .flatten()
                .filter(|p| p["type"] == "image" || p["type"] == "input_image")
                .enumerate()
            {
                if let Some(v) = p["image_url"]
                    .as_str()
                    .filter(|s| s.starts_with("data:image/"))
                {
                    out.push(("tool", i, v.into()))
                } else if let (Some(m), Some(d)) = (p["mimeType"].as_str(), p["data"].as_str()) {
                    out.push(("tool", i, format!("data:{m};base64,{d}").into()))
                }
            }
        }
        _ => (),
    }
    out
}
pub(super) fn references(item: &Value) -> Vec<Value> {
    sources(item)
        .iter()
        .map(|(kind, index, _)| json!({"kind":kind,"index":index}))
        .collect()
}
fn file(path: &Path, private: Option<&str>, max: u64) -> Option<std::fs::File> {
    #[cfg(windows)]
    let f = workspace::windows::read_file(path, private)?;
    #[cfg(not(windows))]
    let f = workspace::pinned(path, false, private).ok()?;
    let m = f.metadata().ok()?;
    #[cfg(unix)]
    if std::os::unix::fs::MetadataExt::nlink(&m) != 1 {
        return None;
    }
    (m.is_file() && m.len() <= max).then_some(f)
}
fn recorded(thread: &Value, turn: &str, id: &str) -> Option<String> {
    let home = super::CodexTasks::new()
        .socket_path
        .parent()?
        .parent()?
        .join("sessions");
    let path = Path::new(thread["path"].as_str()?);
    if !path.starts_with(home) || path.extension()? != "jsonl" {
        return None;
    }
    read_record(file(path, Some(".codex"), 128 << 20)?, thread, turn, id)
}
fn recorded_user(thread: &Value, turn: &str, id: &str, index: usize) -> Option<String> {
    let home = super::CodexTasks::new()
        .socket_path
        .parent()?
        .parent()?
        .join("sessions");
    let path = Path::new(thread["path"].as_str()?);
    if !path.starts_with(home) || path.extension()? != "jsonl" {
        return None;
    }
    read_user_record(
        file(path, Some(".codex"), 128 << 20)?,
        thread,
        turn,
        id,
        index,
    )
}
fn read_user_record(
    reader: impl Read,
    thread: &Value,
    turn: &str,
    id: &str,
    index: usize,
) -> Option<String> {
    for (i, line) in BufReader::new(reader.take(128 << 20)).lines().enumerate() {
        let v: Value = serde_json::from_str(&line.ok()?).ok()?;
        let p = &v["payload"];
        if i == 0 && (v["type"] != "session_meta" || p["id"] != thread["id"]) {
            return None;
        }
        if v["type"] == "response_item"
            && p["role"] == "user"
            && p["id"] == id
            && p["internal_chat_message_metadata_passthrough"]["turn_id"] == turn
        {
            return p["content"]
                .as_array()?
                .iter()
                .filter(|x| x["type"] == "input_image")
                .nth(index)?["image_url"]
                .as_str()
                .filter(|s| s.starts_with("data:image/"))
                .map(str::to_owned);
        }
    }
    None
}
fn read_record(reader: impl Read, thread: &Value, turn: &str, id: &str) -> Option<String> {
    let rows = BufReader::new(reader.take(128 << 20));
    let mut anchor = false;
    let mut call = None;
    let mut custom = std::collections::HashMap::<String, (usize, bool)>::new();
    for (i, line) in rows.lines().enumerate() {
        let v: Value = serde_json::from_str(&line.ok()?).ok()?;
        let p = &v["payload"];
        if i == 0 && (v["type"] != "session_meta" || p["id"] != thread["id"]) {
            return None;
        }
        if v["type"] == "event_msg"
            && p["type"] == "item_completed"
            && p["thread_id"] == thread["id"]
            && p["turn_id"] == turn
        {
            anchor = p["item"]["type"] == "ImageView" && p["item"]["id"] == id;
            if p["item"]["type"] == "ImageView" && custom.len() == 1 {
                if let Some((count, matched)) = custom.values_mut().next() {
                    *count += 1;
                    *matched |= anchor;
                }
            } else if p["item"]["type"] == "ImageView" {
                // Interleaved calls cannot be linked unambiguously.
                custom.clear();
            }
        }
        if v["type"] != "response_item"
            || p["internal_chat_message_metadata_passthrough"]["turn_id"] != turn
        {
            continue;
        }
        if p["type"] == "function_call" && p["name"] == "view_image" {
            call = Some(p["call_id"].as_str()?.to_owned())
        }
        if p["type"] == "custom_tool_call"
            && p["name"] == "exec"
            && p["input"]
                .as_str()
                .is_some_and(|s| s.contains("view_image"))
        {
            custom.insert(p["call_id"].as_str()?.to_owned(), (0, false));
        }
        if p["type"] == "custom_tool_call_output" {
            if let Some((count, matched)) = p["call_id"].as_str().and_then(|key| custom.remove(key))
            {
                if count == 1 && matched {
                    let output = json!({"type":"functionCallOutput","output":p["output"]});
                    let found = sources(&output);
                    if found.len() == 1 {
                        return Some(found[0].2.to_string());
                    }
                }
            }
        }
        if p["type"] == "function_call_output"
            && call.is_some()
            && p["call_id"].as_str() == call.as_deref()
            && (anchor || call.as_deref() == Some(id))
        {
            return sources(&json!({"type":"functionCallOutput","output":p["output"]}))
                .first()
                .map(|s| s.2.to_string());
        }
    }
    None
}
fn in_attachments(path: &Path, codex_home: &Path) -> bool {
    let root = codex_home.join("attachments");
    path.strip_prefix(root).is_ok_and(|p| {
        p.components()
            .all(|c| matches!(c, std::path::Component::Normal(_)))
    })
}
// Codex 把会话生成的图片放在工作区外。只允许当前线程自己的日期目录，
// 路径仍须来自服务端重读的消息，随后逐层以 O_NOFOLLOW 打开。
fn in_visualizations(path: &Path, codex_home: &Path, thread_id: &str) -> bool {
    if uuid::Uuid::parse_str(thread_id).is_err() {
        return false;
    }
    let Ok(relative) = path.strip_prefix(codex_home.join("visualizations")) else {
        return false;
    };
    let mut parts = relative.components();
    for len in [4, 2, 2] {
        let Some(std::path::Component::Normal(part)) = parts.next() else {
            return false;
        };
        if !part
            .to_str()
            .is_some_and(|s| s.len() == len && s.bytes().all(|b| b.is_ascii_digit()))
        {
            return false;
        }
    }
    if parts.next() != Some(std::path::Component::Normal(thread_id.as_ref())) {
        return false;
    }
    !parts.as_path().as_os_str().is_empty()
        && parts.all(|part| {
            matches!(part,
        std::path::Component::Normal(name) if name.to_str().is_some_and(workspace::allowed))
        })
}
fn bytes(thread: &Value, kind: &str, value: &str) -> Option<(&'static str, Vec<u8>)> {
    let bytes = if let Some((mime, data)) = tool_image_from_data_url(value) {
        decode_tool_image(&mime, &data)?
    } else {
        let root = Path::new(thread["cwd"].as_str()?);
        if !root.is_absolute() || root.parent().is_none() {
            return None;
        }
        let path = root.join(value);
        let thread_id = thread["id"].as_str()?;
        let bucket = uploads::bucket(thread_id);
        let tasks = super::CodexTasks::new();
        let codex_home = tasks.socket_path.parent()?.parent()?;
        let private = if kind == "user"
            && path.parent() == Some(&bucket)
            && uuid::Uuid::parse_str(path.file_stem()?.to_str()?).is_ok()
        {
            Some(".jmux")
        } else if (kind == "user" && in_attachments(&path, codex_home))
            || (kind == "markdown" && in_visualizations(&path, codex_home, thread_id))
        {
            Some(".codex")
        } else if path.starts_with(root) {
            None
        } else {
            return None;
        };
        let mut b = vec![];
        file(&path, private, MAX)?
            .take(MAX + 1)
            .read_to_end(&mut b)
            .ok()?;
        b
    };
    if bytes.len() as u64 > MAX || !uploads::decodable(&bytes) {
        return None;
    }
    Some((sniff_raster_media_type(&bytes)?, bytes))
}
impl Runtime {
    async fn item(&self, legacy: bool, turn: &str, id: &str) -> Option<Value> {
        if !legacy {
            let page = self
                .call(
                    "thread/items/read",
                    json!({"threadId":self.thread,"turnId":turn,"itemIds":[id]}),
                )
                .await
                .ok()?;
            return page["data"]
                .as_array()?
                .iter()
                .find(|r| r["turnId"] == turn && r["item"]["id"] == id)
                .map(|r| r["item"].clone());
        }
        let mut cursor = Value::Null;
        for _ in 0..16 {
            let page=self.call("thread/turns/list",json!({"threadId":self.thread,"cursor":cursor,"itemsView":"full","limit":5,"sortDirection":"desc"})).await.ok()?;
            if let Some(row) = page["data"].as_array()?.iter().find(|r| r["id"] == turn) {
                return row["items"]
                    .as_array()?
                    .iter()
                    .find(|i| i["id"] == id)
                    .cloned();
            }
            cursor = page["nextCursor"].clone();
            if cursor.is_null() {
                break;
            }
        }
        None
    }
    pub async fn image(
        &self,
        turn: &str,
        id: &str,
        kind: &str,
        index: usize,
    ) -> Option<(&'static str, Vec<u8>)> {
        let thread = self.current().await.ok()?;
        #[cfg(windows)]
        if let Some(scope) = &self.remote {
            scope.verify().ok()?;
            let item = self
                .item(thread["historyMode"] != "paginated", turn, id)
                .await?;
            let (_, _, source) = sources(&item)
                .into_iter()
                .find(|s| s.0 == kind && s.1 == index)?;
            let data = if let Some((mime, encoded)) = tool_image_from_data_url(&source) {
                decode_tool_image(&mime, &encoded)?
            } else {
                let path = if kind == "recorded" {
                    item["path"].as_str()?
                } else {
                    source.as_ref()
                };
                if path.is_empty() {
                    return None;
                }
                super::remote::files::image(
                    self,
                    path,
                    kind == "recorded" && item["type"] == "imageView",
                )
                .await?
            };
            if data.len() as u64 > MAX || !uploads::decodable(&data) {
                return None;
            }
            return Some((sniff_raster_media_type(&data)?, data));
        }
        #[cfg(windows)]
        let _pin = self.verify_workspace().ok()?;
        let item = self
            .item(thread["historyMode"] == "legacy", turn, id)
            .await?;
        let (turn, id, kind) = (turn.to_owned(), id.to_owned(), kind.to_owned());
        tokio::task::spawn_blocking(move || {
            let (_, _, v) = sources(&item)
                .into_iter()
                .find(|s| s.0 == kind && s.1 == index)?;
            if kind == "user-recorded" {
                bytes(&thread, &kind, &recorded_user(&thread, &turn, &id, index)?)
            } else if kind == "recorded" {
                recorded(&thread, &turn, &id)
                    .and_then(|value| bytes(&thread, &kind, &value))
                    .or_else(|| {
                        item["path"]
                            .as_str()
                            .and_then(|path| bytes(&thread, &kind, path))
                    })
            } else {
                bytes(&thread, &kind, &v)
            }
        })
        .await
        .ok()?
    }
}
#[test]
#[cfg(target_os = "linux")]
fn image_sources() {
    use base64::Engine;
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::new_rgb8(3, 4)
        .write_to(&mut png, image::ImageFormat::Png)
        .unwrap();
    let data = format!(
        "data:image/png;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(png.get_ref())
    );
    let root = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    std::fs::create_dir(&root).unwrap();
    std::fs::write(root.join("a.png"), png.get_ref()).unwrap();
    assert!(in_attachments(
        Path::new("/tmp/.codex/attachments/a/p.png"),
        Path::new("/tmp/.codex")
    ));
    assert!(!in_attachments(
        Path::new("/tmp/.codex/attachments/../secret.png"),
        Path::new("/tmp/.codex")
    ));
    assert!(!in_attachments(
        Path::new("/tmp/.codex-other/attachments/p.png"),
        Path::new("/tmp/.codex")
    ));
    let thread = json!({"id":"t","cwd":root});
    let user = json!({"type":"userMessage","content":[{"type":"image","url":data},{"type":"text"},{"type":"localImage","path":"a.png"}]});
    assert_eq!(
        references(&user),
        json!([{"kind":"user","index":0},{"kind":"user","index":1}])
            .as_array()
            .unwrap()
            .clone()
    );
    for (k, _, src) in sources(&user) {
        assert!(bytes(&thread, k, &src).is_some())
    }
    let md = json!({"type":"agentMessage","text":"😀 ![](a.png) `![](b)` ![](https://example.org) [x](z)\n```\n![](x)\n```"});
    assert_eq!(references(&md), vec![json!({"kind":"markdown","index":3})]);
    assert!(bytes(&thread, "markdown", "a.png").is_some());
    assert!(bytes(&thread, "markdown", "../a.png").is_none());
    std::os::unix::fs::symlink(root.join("a.png"), root.join("b.png")).unwrap();
    assert!(bytes(&thread, "tool", "b.png").is_none());
    let log=[json!({"type":"session_meta","payload":{"id":"t"}}),json!({"type":"response_item","payload":{"type":"function_call","call_id":"c","name":"view_image","internal_chat_message_metadata_passthrough":{"turn_id":"u"}}}),json!({"type":"response_item","payload":{"type":"function_call_output","call_id":"c","internal_chat_message_metadata_passthrough":{"turn_id":"u"},"output":[{"type":"input_image","image_url":data}]}})].map(|r|r.to_string()).join("\n");
    assert!(read_record(log.as_bytes(), &thread, "wrong", "c").is_none());
    let user_log=[json!({"type":"session_meta","payload":{"id":"t"}}),json!({"type":"response_item","payload":{"id":"user-id","role":"user","internal_chat_message_metadata_passthrough":{"turn_id":"turn-id"},"content":[{"type":"input_image","image_url":data}]}})].map(|r|r.to_string()).join("\n");
    assert!(read_user_record(user_log.as_bytes(), &thread, "wrong", "user-id", 0).is_none());
    assert!(read_user_record(user_log.as_bytes(), &thread, "turn-id", "wrong", 0).is_none());
    assert!(read_user_record(user_log.as_bytes(), &thread, "turn-id", "user-id", 0).is_some());
    assert_eq!(
        references(&json!({"type":"userMessage","content":[{"type":"image","fileId":"opaque"}]})),
        vec![json!({"kind":"user-recorded","index":0})]
    );
    let v = read_record(log.as_bytes(), &thread, "u", "c").unwrap();
    assert!(bytes(&thread, "recorded", &v).is_some());
    assert!(bytes(&thread, "tool", &v).is_some());
    let custom_log = [
        json!({"type":"session_meta","payload":{"id":"t"}}),
        json!({"type":"response_item","payload":{"type":"custom_tool_call","name":"exec","call_id":"call-1","input":"await tools.view_image(...) 😄","internal_chat_message_metadata_passthrough":{"turn_id":"turn"}}}),
        json!({"type":"event_msg","payload":{"type":"item_completed","thread_id":"t","turn_id":"turn","item":{"type":"ImageView","id":"image-1","path":"file:///tmp/image.png"}}}),
        json!({"type":"response_item","payload":{"type":"custom_tool_call_output","call_id":"call-1","internal_chat_message_metadata_passthrough":{"turn_id":"turn"},"output":[{"type":"input_text","text":"ok"},{"type":"input_image","image_url":data}]}}),
    ].map(|r| r.to_string()).join("\n");
    let recovered = read_record(custom_log.as_bytes(), &thread, "turn", "image-1").unwrap();
    assert!(bytes(&thread, "recorded", &recovered).is_some());
    assert!(read_record(custom_log.as_bytes(), &thread, "turn", "other").is_none());
    assert!(read_record(custom_log.as_bytes(), &thread, "other", "image-1").is_none());
    assert_eq!(
        references(&json!({"type":"imageView","path":"file:///tmp/image.png"})),
        vec![json!({"kind":"recorded","index":0})]
    );
    std::fs::remove_dir_all(root).unwrap();
}

#[test]
fn visualizations_are_scoped_to_the_thread() {
    let home = Path::new("/tmp/demo/.codex");
    let id = uuid::Uuid::new_v4().to_string();
    let other = uuid::Uuid::new_v4().to_string();
    let root = home.join("visualizations/2026/12/23").join(&id);
    assert!(in_visualizations(&root.join("pair.png"), home, &id));
    assert!(in_visualizations(&root.join("nested/image.png"), home, &id));
    assert!(!in_visualizations(&root.join("pair.png"), home, &other));
    for path in [
        root.clone(),
        root.join("../foreign.png"),
        root.join(".codex/secret.png"),
        home.join("attachments").join(&id).join("a.png"),
        home.join("visualizations/2026/xx/23")
            .join(&id)
            .join("a.png"),
    ] {
        assert!(!in_visualizations(&path, home, &id));
    }
}

#[cfg(all(test, windows))]
#[test]
fn windows_image_scope() {
    let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
    let cwd = base.join("工作区");
    std::fs::create_dir_all(&cwd).unwrap();
    let id = uuid::Uuid::new_v4().to_string();
    let thread = json!({"id":id,"cwd":cwd});
    let image = cwd.join("截图.png");
    image::DynamicImage::new_rgb8(3, 4).save(&image).unwrap();
    assert_eq!(
        bytes(&thread, "markdown", image.to_str().unwrap())
            .unwrap()
            .0,
        "image/png"
    );
    assert!(bytes(&thread, "tool", "../工作区/截图.png").is_none());
    assert!(bytes(&thread, "tool", "file:///C:/fake.png").is_none());
    let md = json!({"type":"agentMessage","text":format!("![图]({})",image.display().to_string().replace('\\',"/"))});
    assert_eq!(references(&md), vec![json!({"kind":"markdown","index":0})]);
    let generated = base
        .join("visualizations/2026/12/26")
        .join(&id)
        .join("output.png");
    assert!(in_visualizations(&generated, &base, &id));
    assert!(!in_visualizations(
        &generated,
        &base,
        &uuid::Uuid::new_v4().to_string()
    ));
    assert!(bytes(&thread, "markdown", generated.to_str().unwrap()).is_none());
    std::fs::remove_dir_all(base).unwrap();
}
