//! 会话仍由原工作目录绑定。仅文件面板可按独立的授权根浏览。
use super::{drives, listing, workspaces, Directory, Roots};
use crate::{
    errors::AppError,
    workspace::{file_response, unavailable},
};
use serde_json::{json, Value};
use std::path::Path;

impl Roots {
    fn browser_root(&self, body: &Value) -> Result<Option<Directory>, AppError> {
        let Some(raw) = body.get("browseRootId") else {
            return Ok(None);
        };
        let id = raw.as_str().ok_or_else(unavailable)?;
        self.select(Some(id)).map(Some).ok_or_else(unavailable)
    }
    async fn list_files(&self, cwd: &str, path: &str, body: &Value) -> Result<Value, AppError> {
        let pin = self.browser_root(body)?;
        let base = match &pin {
            Some(dir) => dir.path.to_str().ok_or_else(unavailable)?,
            None => cwd,
        };
        let mut result = listing(base, path, body).await?;
        if !Path::new(path).starts_with(cwd) {
            if let Some(entries) = result["entries"].as_array_mut() {
                entries.retain(|entry| entry["name"] != ".env");
            }
        }
        if body["browse"] == true {
            result["fileRoots"] = json!(self.0);
            result["fileDrives"] = json!(drives());
        }
        Ok(result)
    }
    fn preview(
        &self,
        cwd: &str,
        path: &str,
        body: &Value,
    ) -> Result<axum::response::Response, AppError> {
        let Some(pin) = self.browser_root(body)? else {
            return file_response(cwd, path, body["download"] == true);
        };
        // 浏览根不授予下载和会话目录以外的环境文件读取权限。
        if body["download"] == true
            || body["ticket"] == true
            || (!Path::new(path).starts_with(cwd) && Path::new(path).ends_with(".env"))
        {
            return Err(unavailable());
        }
        file_response(pin.path.to_str().ok_or_else(unavailable)?, path, false)
    }
}

pub async fn browser_listing(cwd: &str, path: &str, body: &Value) -> Result<Value, AppError> {
    workspaces()
        .ok_or_else(unavailable)?
        .list_files(cwd, path, body)
        .await
}
pub fn browser_file(
    cwd: &str,
    path: &str,
    body: &Value,
) -> Result<axum::response::Response, AppError> {
    workspaces()
        .ok_or_else(unavailable)?
        .preview(cwd, path, body)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn conversation_drive_browser() {
        let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        let first = base.join("one");
        let second = base.join("two");
        let project = first.join("project");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::create_dir_all(&second).unwrap();
        std::fs::write(second.join("note.txt"), "fixture").unwrap();
        std::fs::write(second.join(".env"), "fixture").unwrap();
        let roots = Roots::parse(first.to_str(), Some(&json!([second]).to_string())).unwrap();
        let cwd = project.to_str().unwrap();
        let other = second.to_str().unwrap();
        let body = json!({"browse":true,"page":0});
        let info = roots.list_files(cwd, cwd, &body).await.unwrap();
        assert_eq!(info["fileRoots"].as_array().unwrap().len(), 2);
        assert!(info["fileDrives"]
            .as_array()
            .unwrap()
            .iter()
            .any(|s| s == &cwd[..3]));
        assert!(roots.list_files(cwd, other, &body).await.is_err());
        let mut req = body.clone();
        req["browseRootId"] = info["fileRoots"][0]["id"].clone();
        assert!(roots
            .list_files(cwd, first.to_str().unwrap(), &req)
            .await
            .is_ok());
        assert!(roots.list_files(cwd, other, &req).await.is_err());
        req["browseRootId"] = info["fileRoots"][1]["id"].clone();
        let list = roots.list_files(cwd, other, &req).await.unwrap();
        assert_eq!(list["entries"].as_array().unwrap().len(), 1);
        let note = second.join("note.txt");
        let path = note.to_str().unwrap();
        assert!(roots.preview(cwd, path, &req).is_ok());
        assert!(roots.preview(cwd, path, &body).is_err());
        assert!(roots
            .preview(cwd, second.join(".env").to_str().unwrap(), &req)
            .is_err());
        assert!(roots
            .list_files(cwd, base.to_str().unwrap(), &req)
            .await
            .is_err());
        assert!(roots
            .list_files(cwd, second.join("..").to_str().unwrap(), &req)
            .await
            .is_err());
        std::fs::rename(&second, base.join("old")).unwrap();
        std::fs::create_dir(&second).unwrap();
        assert!(roots.list_files(cwd, other, &req).await.is_err());
        req["browseRootId"] = json!("missing");
        assert!(roots.list_files(cwd, cwd, &req).await.is_err());
        std::fs::remove_dir_all(base).unwrap();
    }
}
