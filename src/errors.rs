// SPDX-License-Identifier: MIT
//! Structured API error carried through handlers; renders the canonical
//! `{ "error": message, "code": code }` body.

use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use serde_json::{Map, Value};

/// 只有校验所有者和会话身份后才能报告占用。未授权和不存在返回相同结果。
#[cfg(any(windows, target_os = "linux"))]
#[derive(Debug, PartialEq, Eq, serde::Serialize)]
pub enum TerminalAttachError {
    #[serde(rename = "SESSION_BUSY")]
    Busy,
    #[serde(rename = "SESSION_GONE")]
    Gone,
    #[serde(rename = "SESSION_UNAVAILABLE")]
    Unavailable,
}

#[derive(Debug, Clone)]
pub struct AppError {
    pub status: u16,
    pub code: Option<String>,
    pub message: String,
    pub extra: Map<String, Value>,
}

impl AppError {
    pub fn new(status: u16, code: &str, message: impl Into<String>) -> Self {
        Self {
            status,
            code: Some(code.to_string()),
            message: message.into(),
            extra: Map::new(),
        }
    }

    pub fn bare(status: u16, message: impl Into<String>) -> Self {
        Self {
            status,
            code: None,
            message: message.into(),
            extra: Map::new(),
        }
    }

    pub fn with_extra(mut self, key: &str, value: Value) -> Self {
        self.extra.insert(key.to_string(), value);
        self
    }

    pub fn body(&self) -> Value {
        let mut map = Map::new();
        map.insert("error".into(), Value::String(self.message.clone()));
        if let Some(code) = &self.code {
            map.insert("code".into(), Value::String(code.clone()));
        }
        for (k, v) in &self.extra {
            map.insert(k.clone(), v.clone());
        }
        Value::Object(map)
    }

    pub fn into_response(self) -> Response {
        let status = StatusCode::from_u16(self.status).unwrap_or(StatusCode::BAD_REQUEST);
        (status, axum::Json(self.body())).into_response()
    }
}

impl From<AppError> for Response {
    fn from(value: AppError) -> Self {
        value.into_response()
    }
}
