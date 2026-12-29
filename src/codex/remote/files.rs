//! 路径由远端平台解释。新建页只在选定的目录内列出文件，其他读写经当前线程绑定的 App Server。
//! fs/* 只提供路径和元数据，不能提供本地句柄锁或硬链接计数。
use super::{denied, folders, invalid};
use crate::{
    capabilities::Capability,
    codex::{
        actions::{invalid as bad_request, Permit},
        runtime::{stale, Runtime},
    },
    errors::AppError,
};
use axum::response::{IntoResponse, Response};
use base64::{engine::general_purpose::STANDARD, Engine};
use futures_util::{stream, StreamExt};
use serde_json::{json, Value};
use std::collections::VecDeque;
use uuid::Uuid;

const PREVIEW_LIMIT: usize = 5 * 1024 * 1024;
const FILE_LIMIT: usize = 10 * 1024 * 1024;
const PAGE: usize = 80;
const STAGE: &str = ".jmux-upload-";

fn separator(path: &str) -> char {
    if path.starts_with('/') {
        '/'
    } else {
        '\\'
    }
}

fn join(parent: &str, name: &str) -> String {
    let sep = separator(parent);
    format!("{}{sep}{name}", parent.trim_end_matches(sep))
}

fn safe_name(name: &str, windows: bool) -> bool {
    let lower = name.to_ascii_lowercase();
    !name.contains(['/', '\\', ':'])
        && crate::workspace::allowed(&lower)
        && !lower.starts_with(STAGE)
        && !lower.starts_with(".env.")
        && !matches!(lower.as_str(), ".git" | ".npmrc" | ".netrc")
        && !(windows
            && name
                .as_bytes()
                .windows(2)
                .any(|w| w[0] == b'~' && w[1].is_ascii_digit()))
}

fn within(cwd: &str, path: &str) -> bool {
    if !folders::valid_path(cwd) || !folders::within(cwd, path) {
        return false;
    }
    let sep = separator(path);
    let tail = &path[if sep == '/' { 1 } else { 3 }..];
    tail.is_empty() || tail.split(sep).all(|part| safe_name(part, sep == '\\'))
}

async fn current(rt: &Runtime) -> Result<String, AppError> {
    rt.remote.as_ref().ok_or_else(denied)?.verify()?;
    let thread = rt.current().await?;
    let cwd = thread["cwd"]
        .as_str()
        .filter(|p| within(p, p))
        .ok_or_else(denied)?;
    Ok(cwd.to_owned())
}

#[derive(PartialEq, Eq, Debug)]
struct Metadata {
    created: i64,
    modified: i64,
    size: Option<u64>,
}

fn parse_metadata(data: &Value, directory: bool) -> Option<Metadata> {
    if data["isSymlink"] != false
        || data["isDirectory"] != directory
        || data["isFile"] != !directory
    {
        return None;
    }
    Some(Metadata {
        created: data["createdAtMs"].as_i64()?,
        modified: data["modifiedAtMs"].as_i64()?,
        size: data["sizeBytes"].as_u64(),
    })
}

async fn metadata(rt: &Runtime, path: &str, directory: bool) -> Result<Metadata, AppError> {
    let value = rt.call("fs/getMetadata", json!({"path":path})).await?;
    parse_metadata(&value, directory).ok_or_else(denied)
}

// 从盘根开始逐段核验，不能只检查最后一级。调用者先按 cwd 校验完整目标。
fn parents(path: &str) -> impl Iterator<Item = &str> {
    let sep = separator(path);
    let root = if sep == '/' { 1 } else { 3 };
    std::iter::once(&path[..root]).chain(
        path.match_indices(sep)
            .filter(move |(i, _)| *i >= root)
            .map(move |(i, _)| &path[..i]),
    )
}

async fn chain(rt: &Runtime, path: &str, directory: bool) -> Result<Vec<Metadata>, AppError> {
    let mut result = Vec::new();
    for part in parents(path).filter(|p| *p != path) {
        result.push(metadata(rt, part, true).await?);
    }
    result.push(metadata(rt, path, directory).await?);
    Ok(result)
}

fn decode(encoded: &str, size: u64, limit: usize) -> Result<Vec<u8>, AppError> {
    if size > limit as u64 || encoded.len() != 4 * (size as usize).div_ceil(3) {
        return Err(invalid());
    }
    let bytes = STANDARD.decode(encoded).map_err(|_| invalid())?;
    if bytes.len() as u64 != size {
        return Err(stale());
    }
    Ok(bytes)
}

async fn read(
    rt: &Runtime,
    cwd: &str,
    path: &str,
    limit: usize,
) -> Result<Option<Vec<u8>>, AppError> {
    if path == cwd || !within(cwd, path) {
        return Err(denied());
    }
    read_checked(rt, path, limit).await
}

// 只由已核验工作区或下方的会话图片策略调用。两者使用相同的逐段元数据和大小检查。
async fn read_checked(rt: &Runtime, path: &str, limit: usize) -> Result<Option<Vec<u8>>, AppError> {
    let before = chain(rt, path, false).await?;
    // 旧协议不返回长度，不能在未知大小时调用整文件读取。
    let Some(size) = before
        .last()
        .and_then(|m| m.size)
        .filter(|n| *n <= limit as u64)
    else {
        return Ok(None);
    };
    let result = rt.call("fs/readFile", json!({"path":path})).await?;
    let bytes = decode(
        result["dataBase64"].as_str().ok_or_else(invalid)?,
        size,
        limit,
    )?;
    if chain(rt, path, false).await? != before {
        return Err(stale());
    }
    Ok(Some(bytes))
}

// 只允许 App Server 记录的当前会话图片。不能从浏览根、请求路径或 Markdown 推导私有目录。
fn visualization(home: &str, thread: &str, path: &str) -> bool {
    let sep = separator(home);
    let Some((parent, dir)) = home.rsplit_once(sep) else {
        return false;
    };
    if dir != ".codex" || !folders::valid_path(parent) || path.len() > 4096 {
        return false;
    }
    let Some(rest) = path.strip_prefix(home).and_then(|s| s.strip_prefix(sep)) else {
        return false;
    };
    let parts: Vec<_> = rest.split(sep).collect();
    let ["visualizations", year, month, day, owner, file] = parts.as_slice() else {
        return false;
    };
    let digits = |s: &str, n| s.len() == n && s.bytes().all(|b| b.is_ascii_digit());
    *owner == thread
        && crate::codex::validate_thread_id(thread).is_ok()
        && digits(year, 4)
        && digits(month, 2)
        && digits(day, 2)
        && !file.starts_with('.')
        && !file.contains(['/', '\\', ':'])
        && safe_name(file, sep == '\\')
        && folders::valid_path(&join(parent, file))
        && file.rsplit_once('.').is_some_and(|(_, ext)| {
            matches!(
                ext.to_ascii_lowercase().as_str(),
                "png" | "jpg" | "jpeg" | "webp" | "gif"
            )
        })
}

pub(in crate::codex) async fn image(rt: &Runtime, path: &str, recorded: bool) -> Option<Vec<u8>> {
    let cwd = current(rt).await.ok()?;
    let private_image = recorded
        && rt
            .remote
            .as_ref()?
            .remote_codex_home
            .as_deref()
            .is_some_and(|home| visualization(home, &rt.thread, path));
    let data = if private_image {
        read_checked(rt, path, FILE_LIMIT).await.ok()??
    } else if recorded && !within(&cwd, path) {
        let scope = rt.remote.as_ref()?;
        let root = scope.image_root(path)?;
        let bytes = read(rt, &root.1, path, FILE_LIMIT).await.ok()??;
        if scope.image_root(path)? != root {
            return None;
        }
        bytes
    } else {
        read(rt, &cwd, path, FILE_LIMIT).await.ok()??
    };
    (current(rt).await.ok()? == cwd).then_some(data)
}

fn format_preview(path: &str, bytes: Vec<u8>) -> Value {
    let mime = if bytes.starts_with(b"%PDF-") {
        Some("application/pdf")
    } else {
        match ::image::guess_format(&bytes) {
            Ok(::image::ImageFormat::Png) => Some("image/png"),
            Ok(::image::ImageFormat::Jpeg) => Some("image/jpeg"),
            Ok(::image::ImageFormat::Gif) => Some("image/gif"),
            Ok(::image::ImageFormat::WebP) => Some("image/webp"),
            _ => None,
        }
    };
    if let Some(media) = mime {
        return json!({"mediaType":media,"dataBase64":STANDARD.encode(bytes)});
    }
    match String::from_utf8(bytes) {
        Ok(text) if !text.contains('\0') => json!({"path":path,"content":text}),
        _ => json!({"previewUnavailable":true}),
    }
}

pub(super) fn preview_response(value: Value) -> Result<Response, AppError> {
    let Some(mime) = value["mediaType"].as_str() else {
        return Ok(axum::Json(value).into_response());
    };
    let encoded = value["dataBase64"]
        .as_str()
        .filter(|s| s.len() <= 4 * PREVIEW_LIMIT.div_ceil(3))
        .ok_or_else(invalid)?;
    let bytes = STANDARD.decode(encoded).map_err(|_| invalid())?;
    if bytes.len() > PREVIEW_LIMIT {
        return Err(invalid());
    }
    match mime {
        "application/pdf" => Ok((
            [
                ("Content-Type", "application/pdf"),
                ("Content-Disposition", "attachment"),
            ],
            bytes,
        )
            .into_response()),
        "image/png" | "image/jpeg" | "image/gif" | "image/webp" => {
            Ok(([("Content-Type", mime)], bytes).into_response())
        }
        _ => Err(invalid()),
    }
}

fn rank(name: &str, query: &str) -> Option<u8> {
    let lower = name.to_lowercase();
    if lower == query {
        Some(0)
    } else if lower.starts_with(query) {
        Some(1)
    } else if lower.contains(query) {
        Some(2)
    } else {
        let mut chars = lower.chars();
        query.chars().all(|c| chars.any(|ch| ch == c)).then_some(3)
    }
}

fn descend(name: &str, depth: usize) -> bool {
    depth < 24
        && !matches!(
            name,
            "node_modules" | "target" | ".cache" | ".venv" | "__pycache__" | "dist" | "build"
        )
}

fn child_names(list: &Value, cwd: &str, dir: &str) -> Result<Vec<(bool, String)>, AppError> {
    let mut children = Vec::new();
    for entry in list["entries"].as_array().ok_or_else(invalid)? {
        let Some(name) = entry["fileName"].as_str() else {
            continue;
        };
        if !safe_name(name, separator(cwd) == '\\') || !within(cwd, &join(dir, name)) {
            continue;
        }
        let directory = match (entry["isDirectory"].as_bool(), entry["isFile"].as_bool()) {
            (Some(true), Some(false)) => true,
            (Some(false), Some(true)) => false,
            _ => continue,
        };
        children.push((directory, name.to_owned()));
    }
    children.sort_unstable_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));
    children.dedup();
    Ok(children)
}

pub(super) async fn listing(
    rt: &Runtime,
    cwd: &str,
    dir: &str,
    body: &Value,
) -> Result<Value, AppError> {
    if !within(cwd, dir) {
        return Err(denied());
    }
    let query = body["query"].as_str().unwrap_or("").to_lowercase();
    if !query.is_empty() && (query.len() > 255 || !safe_name(&query, false)) {
        return Err(bad_request());
    }
    let page = match body.get("page") {
        None | Some(Value::Null) => 0,
        Some(v) => {
            usize::try_from(v.as_u64().ok_or_else(bad_request)?).map_err(|_| bad_request())?
        }
    };
    let mut queue = VecDeque::from([(dir.to_owned(), String::new(), 0usize)]);
    let mut hits = Vec::new();
    let mut metadata_budget = 512usize;
    let mut remaining = 30_000usize;
    let mut visited = 0;
    let mut truncated = false;
    while let Some((folder, prefix, depth)) = queue.pop_front() {
        if visited >= 128 || remaining == 0 || metadata_budget == 0 {
            truncated = true;
            break;
        }
        visited += 1;
        let before = chain(rt, &folder, true).await?;
        let data = rt.call("fs/readDirectory", json!({"path":folder})).await?;
        let names = child_names(&data, cwd, &folder)?;
        let has_more = page.saturating_add(1).saturating_mul(PAGE) < names.len();
        let mut candidates: Vec<_> = if query.is_empty() {
            names
                .into_iter()
                .skip(page.saturating_mul(PAGE))
                .take(PAGE)
                .collect()
        } else {
            let count = names.len();
            truncated |= count > remaining;
            let entries = names
                .into_iter()
                .take(remaining)
                .filter(|(is_dir, name)| {
                    rank(name, &query).is_some() || (*is_dir && descend(name, depth))
                })
                .collect();
            remaining = remaining.saturating_sub(count);
            entries
        };
        // 限制实际网络请求数，避免一个高扇出目录占满控制连接。
        if candidates.len() > metadata_budget {
            truncated = true;
            candidates.truncate(metadata_budget);
        }
        metadata_budget -= candidates.len();
        // 目录列表不包含 isSymlink，任何返回前端或继续遍历的条目均需单独查询。
        let rows = stream::iter(candidates)
            .map(|(is_dir, name)| {
                let path = join(&folder, &name);
                async move {
                    let raw = rt.call("fs/getMetadata", json!({"path":path})).await?;
                    Ok::<_, AppError>(
                        parse_metadata(&raw, is_dir).map(|meta| (is_dir, name, path, meta.size)),
                    )
                }
            })
            .buffered(8)
            .collect::<Vec<_>>()
            .await;
        if chain(rt, &folder, true).await? != before {
            return Err(stale());
        }
        let mut entries = Vec::new();
        for row in rows {
            let Some((is_dir, name, path, size)) = row? else {
                continue;
            };
            let kind = if is_dir { "directory" } else { "file" };
            if query.is_empty() {
                let mut item = json!({"kind":kind,"name":name});
                if !is_dir {
                    item["size"] = json!(size)
                }
                entries.push(item);
            } else {
                let relative = format!("{prefix}{name}");
                if let Some(priority) = rank(&name, &query) {
                    hits.push((priority, depth, !is_dir, relative.clone()));
                }
                if is_dir && descend(&name, depth) {
                    queue.push_back((path, format!("{relative}/"), depth + 1));
                }
            }
        }
        if query.is_empty() {
            return Ok(json!({"entries":entries,"hasMore":has_more}));
        }
    }
    hits.sort_unstable();
    truncated |= hits.len() > 100;
    let entries: Vec<_> = hits
        .into_iter()
        .take(100)
        .map(|(_, _, file, path)| {
            let name = path.rsplit('/').next().unwrap_or(&path);
            json!({"name":name,"path":path,"kind":if file{"file"}else{"directory"}})
        })
        .collect();
    Ok(json!({"entries":entries,"hasMore":false,"truncated":truncated}))
}

pub(super) async fn files(
    rt: &Runtime,
    body: &Value,
    preview: bool,
    root: Option<&str>,
) -> Result<Value, AppError> {
    let cwd = current(rt).await?;
    if body["expectedRoot"] != cwd {
        return Err(stale());
    }
    let base = root.unwrap_or(&cwd);
    let path = body[if preview { "path" } else { "directory" }]
        .as_str()
        .ok_or_else(bad_request)?;
    if !within(base, path) || body["download"] == true || body["ticket"] == true {
        return Err(denied());
    }
    let value = if preview {
        if path.to_ascii_lowercase().ends_with(".apk") {
            return Ok(json!({"previewUnavailable":true}));
        }
        match read(rt, base, path, PREVIEW_LIMIT).await? {
            Some(bytes) => format_preview(path, bytes),
            None => json!({"previewUnavailable":true}),
        }
    } else {
        listing(rt, base, path, body).await?
    };
    if current(rt).await? != cwd {
        return Err(stale());
    }
    Ok(value)
}

fn upload_error() -> AppError {
    AppError::new(
        502,
        "REMOTE_UPLOAD_UNCONFIRMED",
        "远程附件写入或清理结果未确认，请在远端核对后再操作。",
    )
}

fn attachment_path(folder: &str, name: &str) -> String {
    let extension = name
        .rsplit_once('.')
        .map(|(_, ext)| ext)
        .filter(|ext| {
            !ext.is_empty() && ext.len() <= 12 && ext.chars().all(|c| c.is_ascii_alphanumeric())
        })
        .unwrap_or("bin");
    join(folder, &format!("{}.{extension}", Uuid::new_v4()))
}

fn check_upload(items: &[(String, Vec<u8>)]) -> Result<(), AppError> {
    if items.len() > 4
        || items.iter().any(|(name, data)| {
            name.len() > 255 || !safe_name(name, true) || data.is_empty() || data.len() > FILE_LIMIT
        })
    {
        return Err(bad_request());
    }
    Ok(())
}

// 元数据协议不支持条件删除。只有确认为本次写入且未变动的单个文件可以删除。
// 永远不递归清理，任何额外文件或身份变化都必须留给远端用户确认。
struct Stage {
    cwd: String,
    dir: String,
    created: Vec<i64>,
    written: Vec<(String, Metadata)>,
}
impl Stage {
    async fn verify(&self, rt: &Runtime, permit: &Permit) -> Result<(), AppError> {
        permit.verify(rt)?;
        if !Capability::Upload.enabled()
            || !Capability::Task.enabled()
            || current(rt).await? != self.cwd
        {
            return Err(stale());
        }
        let now = chain(rt, &self.dir, true).await?;
        if now
            .iter()
            .map(|m| m.created)
            .ne(self.created.iter().copied())
        {
            return Err(stale());
        }
        Ok(())
    }

    async fn store(
        &mut self,
        rt: &Runtime,
        permit: &Permit,
        items: &[(String, Vec<u8>)],
    ) -> Result<Vec<(String, String)>, AppError> {
        let mut manifest = Vec::new();
        for (name, data) in items {
            self.verify(rt, permit).await?;
            let path = attachment_path(&self.dir, name);
            if !folders::within(&self.dir, &path) {
                return Err(bad_request());
            }
            let list = rt
                .call("fs/readDirectory", json!({"path":self.dir}))
                .await?;
            let names = list["entries"].as_array().ok_or_else(invalid)?;
            if names.len() != self.written.len()
                || names.iter().any(|entry| {
                    !entry["fileName"].as_str().is_some_and(|leaf| {
                        entry["isFile"] == true
                            && self
                                .written
                                .iter()
                                .any(|(p, _)| *p == join(&self.dir, leaf))
                    })
                })
            {
                return Err(stale());
            }
            rt.dispatch(
                "fs/writeFile",
                json!({"path":path,"dataBase64":STANDARD.encode(data)}),
                Some(permit.clone()),
            )
            .await?;
            let meta = metadata(rt, &path, false).await?;
            if meta.size != Some(data.len() as u64) {
                return Err(upload_error());
            }
            self.written.push((path.clone(), meta));
            manifest.push((name.clone(), path));
        }
        self.verify(rt, permit).await?;
        for (path, saved) in &self.written {
            if metadata(rt, path, false).await? != *saved {
                return Err(stale());
            }
        }
        Ok(manifest)
    }

    async fn rollback(&self, rt: &Runtime, permit: &Permit) -> Result<(), AppError> {
        for (path, saved) in self.written.iter().rev() {
            self.verify(rt, permit).await?;
            if metadata(rt, path, false).await? != *saved {
                return Err(stale());
            }
            rt.dispatch(
                "fs/remove",
                json!({"path":path,"recursive":false,"force":false}),
                Some(permit.clone()),
            )
            .await?;
        }
        self.verify(rt, permit).await?;
        rt.dispatch(
            "fs/remove",
            json!({"path":self.dir,"recursive":false,"force":false}),
            Some(permit.clone()),
        )
        .await?;
        Ok(())
    }
}

pub(in crate::codex) async fn upload(
    rt: &Runtime,
    permit: &Permit,
    attachments: &[(String, Vec<u8>)],
) -> Result<Vec<(String, String)>, AppError> {
    if attachments.is_empty() {
        return Ok(Vec::new());
    }
    if !Capability::Upload.enabled() || !Capability::Task.enabled() {
        return Err(denied());
    }
    check_upload(attachments)?;
    permit.verify(rt)?;
    let cwd = current(rt).await?;
    let dir = join(&cwd, &format!("{STAGE}{}", Uuid::new_v4()));
    if !folders::within(&cwd, &dir) {
        return Err(bad_request());
    }
    let mut created: Vec<_> = chain(rt, &cwd, true)
        .await?
        .into_iter()
        .map(|m| m.created)
        .collect();
    // 不传 resolveSymlinksThrough，要求远端自行逐段无链接创建。禁止退回普通递归建目录。
    let receipt = rt
        .dispatch(
            "fs/createUniqueDirectory",
            json!({"path":dir}),
            Some(permit.clone()),
        )
        .await?;
    if receipt["path"] != dir || receipt["subdirectoriesCreated"] != true {
        return Err(upload_error());
    }
    let meta = metadata(rt, &dir, true).await.map_err(|_| upload_error())?;
    if meta.created <= 0 {
        return Err(upload_error());
    }
    created.push(meta.created);
    let mut stage = Stage {
        cwd,
        dir,
        created,
        written: Vec::new(),
    };
    match stage.store(rt, permit, attachments).await {
        Ok(files) => Ok(files),
        Err(err) => {
            stage
                .rollback(rt, permit)
                .await
                .map_err(|_| upload_error())?;
            Err(err)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remote_file_scope() {
        for (root, path) in [
            ("/repo", "/repo/src/中文.md"),
            ("/", "/users/example/a.txt"),
            (r"C:\work", r"C:\work\folder\file.png"),
            (r"D:\", r"D:\doc.txt"),
        ] {
            assert!(within(root, path))
        }
        for (root, path) in [
            ("/repo", "/repo2/a"),
            ("/repo", "/repo/../a"),
            ("/repo", "/repo//a"),
            ("/repo", "/repo/.ssh/a"),
            ("/repo", "/repo/.env.local"),
            ("/repo", "/repo/.jmux-upload-abc/a"),
            ("/repo", "/repo/.git/config"),
            (r"C:\repo", r"C:\repo\CON.txt"),
            (r"C:\repo", r"C:\repo\doc.txt:stream"),
            (r"C:\repo", r"C:\repo\.CODEX\a"),
            (r"C:\repo", r"C:\repo\secret~1\a"),
            (r"C:\repo", r"\\server\share\secret"),
            (r"C:\repo", r"D:\repo\a"),
            (r"C:\repo", r"C:\repo\..\a"),
            (r"C:\repo", r"C:\repo\a."),
        ] {
            assert!(!within(root, path), "{path}")
        }
        assert_eq!(
            parents("/repo/a/b").collect::<Vec<_>>(),
            ["/", "/repo", "/repo/a"]
        );
        assert_eq!(
            parents(r"C:\repo\a\b").collect::<Vec<_>>(),
            [r"C:\", r"C:\repo", r"C:\repo\a"]
        );
    }

    #[test]
    fn recorded_visualizations_are_bound_to_the_remote_thread() {
        let id = "10000000-0000-4000-8000-000000000001";
        for home in ["/home/user/.codex", r"C:\Users\test\.codex"] {
            let sep = separator(home);
            let path = |tail: &str| join(home, &tail.replace('/', &sep.to_string()));
            let pic = path(&format!("visualizations/2026/12/27/{id}/preview.png"));
            assert!(visualization(home, id, &pic));
            assert!(!within(if sep == '/' { "/" } else { r"C:\" }, &pic));
            assert!(!visualization(
                home,
                "10000000-0000-4000-8000-000000000002",
                &pic
            ));
            assert!(!visualization("/other/.codex", id, &pic));
            for bad in [
                "",
                "../secret.png",
                "dir/a.png",
                r"..\private.png",
                "thumb.png:other",
                ".env.png",
                "settings.json",
                "unsafe.svg",
            ] {
                assert!(!visualization(home, id, &pic.replace("preview.png", bad)));
            }
            for bad in [
                "sessions/2026/12/27",
                "visualizations/2026/../27",
                "visualizations/2026/12/27/extra",
            ] {
                assert!(!visualization(
                    home,
                    id,
                    &path(&format!("{bad}/{id}/x.png"))
                ));
            }
        }
    }

    #[test]
    fn remote_metadata_and_size() {
        let mut row = json!({"isDirectory":false,"isFile":true,"isSymlink":false,
            "createdAtMs":1,"modifiedAtMs":2,"sizeBytes":3});
        assert_eq!(parse_metadata(&row, false).unwrap().size, Some(3));
        assert!(parse_metadata(&row, true).is_none());
        row["isSymlink"] = json!(true);
        assert!(parse_metadata(&row, false).is_none());
        row["isSymlink"] = Value::Null;
        assert!(parse_metadata(&row, false).is_none());
        row["isSymlink"] = json!(false);
        row["sizeBytes"] = Value::Null;
        assert!(parse_metadata(&row, false).unwrap().size.is_none());
        assert_eq!(decode("YWJj", 3, 3).unwrap(), b"abc");
        assert!(decode("YWJj", 3, 2).is_err());
        assert!(decode("YWJj", 2, 3).is_err());
        assert!(decode("YWJj", u64::MAX, 3).is_err());
        assert!(decode("!!!!", 3, 3).is_err());
    }

    #[test]
    fn remote_listing_names_and_previews() {
        let entries: Vec<_> = ["abc.txt", ".ssh", "..", "a/b", r"a\b", "private/a", "lib"]
            .into_iter()
            .map(|s| json!({"fileName":s,"isDirectory":s=="lib","isFile":s!="lib"}))
            .collect();
        assert_eq!(
            child_names(&json!({"entries":entries}), "/r", "/r").unwrap(),
            vec![(true, "lib".to_owned()), (false, "abc.txt".to_owned())]
        );
        assert_eq!(rank("ReadMe.md", "readme.md"), Some(0));
        assert_eq!(rank("ReadMe.md", "rdm"), Some(3));
        assert_eq!(
            format_preview("/r/a", "中文".as_bytes().to_vec())["content"],
            "中文"
        );
        assert_eq!(
            format_preview("/r/a", vec![0, 1, 2])["previewUnavailable"],
            true
        );
        for (bytes, mime) in [
            (&b"%PDF-fixture"[..], "application/pdf"),
            (&b"\x89PNG\r\n\x1a\n"[..], "image/png"),
        ] {
            let response = preview_response(format_preview("/r/a", bytes.to_vec())).unwrap();
            assert_eq!(response.headers()["content-type"], mime);
        }
    }

    #[tokio::test]
    async fn remote_read_checks_protocol_before_and_after() {
        use futures_util::SinkExt;
        use tokio_tungstenite::{
            tungstenite::{protocol::Role, Message},
            WebSocketStream,
        };
        let (a, b) = tokio::io::duplex(4096);
        let stream = WebSocketStream::from_raw_socket(a, Role::Client, None).await;
        let mut peer = WebSocketStream::from_raw_socket(b, Role::Server, None).await;
        let runtime = Runtime::attach_stream(stream, "fixture", None, None);
        let server = tokio::spawn(async move {
            let mut reads = 0;
            while let Some(Ok(Message::Text(text))) = peer.next().await {
                let req: Value = serde_json::from_str(&text).unwrap();
                let path = req["params"]["path"].as_str().unwrap();
                let result = match req["method"].as_str().unwrap() {
                    "fs/getMetadata" => {
                        let directory = matches!(path, "/" | "/repo" | "/repo/link");
                        let size = match path {
                            "/repo/large" => json!(PREVIEW_LIMIT + 1),
                            "/repo/unknown" => Value::Null,
                            _ => json!(3),
                        };
                        json!({"isDirectory":directory,"isFile":!directory,
                            "isSymlink":path=="/repo/link","sizeBytes":size,
                            "createdAtMs":1,"modifiedAtMs":if path=="/repo/changed" && reads>0 {2}else{1}})
                    }
                    "fs/readFile" => {
                        assert!(matches!(path, "/repo/changed" | "/repo/ok"));
                        reads += 1;
                        json!({"dataBase64":"YWJj"})
                    }
                    _ => panic!("非预期的远端调用"),
                };
                peer.send(Message::text(
                    json!({"id":req["id"],"result":result}).to_string(),
                ))
                .await
                .unwrap();
            }
            reads
        });
        let get = |name: &'static str| read(&runtime, "/repo", name, PREVIEW_LIMIT);
        assert!(get("/other/ok").await.is_err());
        assert!(get("/repo/link/file").await.is_err());
        assert!(get("/repo/unknown").await.unwrap().is_none());
        assert!(get("/repo/large").await.unwrap().is_none());
        assert!(get("/repo/changed").await.is_err());
        assert_eq!(get("/repo/ok").await.unwrap().unwrap(), b"abc");
        drop(runtime);
        assert_eq!(
            tokio::time::timeout(std::time::Duration::from_secs(2), server)
                .await
                .unwrap()
                .unwrap(),
            2
        );
    }

    #[test]
    fn remote_attachment_names_are_not_paths() {
        assert!(check_upload(&[("../outside".into(), vec![1])]).is_err());
        assert!(check_upload(&[(".env".into(), vec![1])]).is_err());
        assert!(check_upload(&[]).is_ok());
        assert!(check_upload(&vec![("x".into(), vec![1]); 5]).is_err());
        let a = attachment_path(r"C:\work", "invoice.csv");
        let b = attachment_path(r"C:\work", "invoice.csv");
        assert!(a.starts_with("C:\\work\\") && a.ends_with(".csv") && !a.contains("invoice"));
        assert_ne!(a, b);
    }
}
