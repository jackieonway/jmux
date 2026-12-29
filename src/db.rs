// SPDX-License-Identifier: MIT
//! SQLite persistence: schema bootstrap and repositories for auth, passkeys,
//! preferences, push subscriptions, completion targets, diagnostics and VAPID.

use std::path::Path;
use std::sync::Mutex;

use rusqlite::{params, Connection, OptionalExtension};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};

use crate::util::{b64url_encode, now_ms, random_b64url};

pub const DEFAULT_CHALLENGE_TTL_MS: i64 = 120 * 1000;

const SCHEMA_SQL: &str = r#"
PRAGMA foreign_keys = ON;

CREATE TABLE IF NOT EXISTS users (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    username TEXT UNIQUE NOT NULL,
    password_hash TEXT NOT NULL,
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
    last_login DATETIME,
    is_active BOOLEAN DEFAULT 1,
    git_name TEXT,
    git_email TEXT,
    has_completed_onboarding BOOLEAN DEFAULT 0,
    locale TEXT DEFAULT NULL
);
CREATE INDEX IF NOT EXISTS idx_users_username ON users(username);
CREATE INDEX IF NOT EXISTS idx_users_active ON users(is_active);

CREATE TABLE IF NOT EXISTS user_notification_preferences (
    user_id INTEGER PRIMARY KEY,
    preferences_json TEXT NOT NULL,
    updated_at DATETIME DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE
);
CREATE TRIGGER IF NOT EXISTS user_notification_preferences_clamp_live_stop_insert
AFTER INSERT ON user_notification_preferences
WHEN json_valid(NEW.preferences_json)
  AND json_extract(NEW.preferences_json, '$.events.liveStop') IS NOT 0
BEGIN
    UPDATE user_notification_preferences
    SET preferences_json = json_set(
      CASE json_type(preferences_json, '$.events')
        WHEN 'object' THEN preferences_json
        ELSE json_set(preferences_json, '$.events', json_object())
      END,
      '$.events.liveStop', json('false')
    )
    WHERE user_id = NEW.user_id;
END;
CREATE TRIGGER IF NOT EXISTS user_notification_preferences_clamp_live_stop_update
AFTER UPDATE OF preferences_json ON user_notification_preferences
WHEN json_valid(NEW.preferences_json)
  AND json_extract(NEW.preferences_json, '$.events.liveStop') IS NOT 0
BEGIN
    UPDATE user_notification_preferences
    SET preferences_json = json_set(
      CASE json_type(preferences_json, '$.events')
        WHEN 'object' THEN preferences_json
        ELSE json_set(preferences_json, '$.events', json_object())
      END,
      '$.events.liveStop', json('false')
    )
    WHERE user_id = NEW.user_id;
END;
CREATE INDEX IF NOT EXISTS idx_user_notification_preferences_user_id ON user_notification_preferences(user_id);

CREATE TABLE IF NOT EXISTS vapid_keys (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    public_key TEXT NOT NULL,
    private_key TEXT NOT NULL,
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS push_subscriptions (
    id INTEGER PRIMARY KEY AUTOINCREMENT,
    user_id INTEGER NOT NULL,
    endpoint TEXT NOT NULL UNIQUE,
    keys_p256dh TEXT NOT NULL,
    keys_auth TEXT NOT NULL,
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
    FOREIGN KEY (user_id) REFERENCES users(id) ON DELETE CASCADE
);
CREATE INDEX IF NOT EXISTS idx_push_subscriptions_user_id ON push_subscriptions(user_id);

CREATE TABLE IF NOT EXISTS projects (
    project_id TEXT PRIMARY KEY NOT NULL,
    project_path TEXT NOT NULL UNIQUE,
    custom_project_name TEXT DEFAULT NULL,
    isStarred BOOLEAN DEFAULT 0
);

CREATE TABLE IF NOT EXISTS sessions (
    session_id TEXT PRIMARY KEY,
    provider TEXT NOT NULL DEFAULT 'claude',
    provider_session_id TEXT,
    custom_name TEXT,
    project_path TEXT,
    jsonl_path TEXT,
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP,
    updated_at DATETIME DEFAULT CURRENT_TIMESTAMP
);
CREATE INDEX IF NOT EXISTS idx_session_ids_lookup ON sessions(session_id);

CREATE TABLE IF NOT EXISTS scan_state (
  id INTEGER PRIMARY KEY CHECK (id = 1),
  last_scanned_at TIMESTAMP NULL
);

CREATE TABLE IF NOT EXISTS app_config (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL,
    created_at DATETIME DEFAULT CURRENT_TIMESTAMP
);

CREATE TABLE IF NOT EXISTS viewport_events (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  received INTEGER NOT NULL,
  device TEXT NOT NULL,
  run TEXT NOT NULL,
  seq INTEGER NOT NULL,
  at INTEGER NOT NULL,
  version TEXT NOT NULL,
  ios TEXT NOT NULL,
  standalone INTEGER NOT NULL,
  event TEXT NOT NULL,
  UNIQUE(run, seq)
);
CREATE INDEX IF NOT EXISTS viewport_events_received ON viewport_events(received);

CREATE TABLE IF NOT EXISTS passkey_credentials (
  id TEXT PRIMARY KEY,
  public_key BLOB NOT NULL,
  counter INTEGER NOT NULL DEFAULT 0,
  device_name TEXT NOT NULL,
  transports TEXT NOT NULL DEFAULT '[]',
  created_at INTEGER NOT NULL,
  last_used_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_passkey_credentials_created_at ON passkey_credentials(created_at DESC);

-- Only explicitly enrolled devices may receive notifications. Old saved
-- subscriptions have no device binding until their owner enables delivery.
CREATE TABLE IF NOT EXISTS push_devices (
    endpoint TEXT PRIMARY KEY REFERENCES push_subscriptions(endpoint) ON DELETE CASCADE,
    credential_id TEXT NOT NULL REFERENCES passkey_credentials(id) ON DELETE CASCADE,
    device_version INTEGER NOT NULL
);

CREATE TABLE IF NOT EXISTS pairing_tokens (
  token_hash TEXT PRIMARY KEY,
  expires_at INTEGER NOT NULL,
  used INTEGER NOT NULL DEFAULT 0 CHECK (used IN (0, 1)),
  created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_pairing_tokens_expires_at ON pairing_tokens(expires_at);

CREATE TABLE IF NOT EXISTS auth_challenges (
  challenge TEXT PRIMARY KEY,
  flow TEXT NOT NULL CHECK (flow IN ('register', 'login')),
  pairing_token_hash TEXT,
  expires_at INTEGER NOT NULL,
  created_at INTEGER NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_auth_challenges_expires_at ON auth_challenges(expires_at);

CREATE TABLE IF NOT EXISTS completion_notification_policy (
  user_id INTEGER PRIMARY KEY,
  desired_web_push INTEGER NOT NULL DEFAULT 0,
  consent_configured INTEGER NOT NULL DEFAULT 0,
  enforcement_enabled INTEGER NOT NULL DEFAULT 0
);

CREATE TABLE IF NOT EXISTS completion_notification_targets (
  user_id INTEGER NOT NULL,
  alias TEXT NOT NULL,
  watched INTEGER NOT NULL DEFAULT 0,
  revision INTEGER NOT NULL DEFAULT 0,
  last_mutation_id TEXT,
  updated_at INTEGER NOT NULL,
  PRIMARY KEY (user_id, alias)
);

CREATE TABLE IF NOT EXISTS completion_notification_outbox (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  user_id INTEGER NOT NULL,
  alias TEXT NOT NULL,
  event TEXT NOT NULL,
  created_at INTEGER NOT NULL,
  delivered_at INTEGER
);

CREATE TABLE IF NOT EXISTS fleet_installations (
  id TEXT PRIMARY KEY,
  role TEXT,
  created_at DATETIME DEFAULT CURRENT_TIMESTAMP
);
CREATE TABLE IF NOT EXISTS fleet_ssh_tunnels (
  id INTEGER PRIMARY KEY AUTOINCREMENT,
  created_at DATETIME DEFAULT CURRENT_TIMESTAMP
);
"#;

#[derive(Debug, Clone)]
pub struct User {
    pub id: i64,
    pub username: String,
}

/// Public user row as exposed by `/api/auth/user` (no password hash).
#[derive(Debug, Clone, serde::Serialize)]
pub struct UserPublicRow {
    pub id: i64,
    pub username: String,
    pub created_at: Option<String>,
    pub last_login: Option<String>,
}

#[derive(Debug, Clone)]
pub struct Credential {
    pub id: String,
    pub public_key: Vec<u8>,
    pub counter: i64,
    pub device_name: String,
    pub transports: Vec<String>,
    pub created_at: i64,
    pub last_used_at: i64,
}

impl Credential {
    pub fn public_json(&self) -> Value {
        json!({
            "id": self.id,
            "deviceName": self.device_name,
            "counter": self.counter,
            "transports": self.transports,
            "createdAt": self.created_at,
            "lastUsedAt": self.last_used_at,
        })
    }
}

#[derive(Debug, Clone)]
pub struct PairingCheck {
    pub valid: bool,
    pub token_hash: Option<String>,
    pub expires_at: Option<i64>,
    pub reason: Option<&'static str>,
}

#[derive(Debug, Clone)]
pub struct ConsumedChallenge {
    pub pairing_token_hash: Option<String>,
}

pub struct Db {
    conn: Mutex<Connection>,
}

pub fn hash_pairing_code(code: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(code.trim().as_bytes());
    format!("{:x}", hasher.finalize())
}

fn parse_transports(raw: &str) -> Vec<String> {
    serde_json::from_str::<Vec<Value>>(raw)
        .map(|items| {
            items
                .into_iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default()
}

impl Db {
    pub fn open(path: &Path) -> Result<Self, String> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = std::fs::set_permissions(parent, std::fs::Permissions::from_mode(0o700));
            }
        }
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        let db = Self {
            conn: Mutex::new(conn),
        };
        {
            let guard = db.conn.lock().unwrap();
            guard
                .execute_batch("PRAGMA journal_mode = WAL;")
                .map_err(|e| e.to_string())?;
            guard.execute_batch(SCHEMA_SQL).map_err(|e| e.to_string())?;
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let base = path.to_string_lossy().to_string();
            for candidate in [base.clone(), format!("{base}-wal"), format!("{base}-shm")] {
                let _ =
                    std::fs::set_permissions(&candidate, std::fs::Permissions::from_mode(0o600));
            }
        }
        Ok(db)
    }

    // ---- app config -----------------------------------------------------

    pub fn get_config(&self, key: &str) -> Option<String> {
        let guard = self.conn.lock().unwrap();
        guard
            .query_row(
                "SELECT value FROM app_config WHERE key = ?",
                params![key],
                |row| row.get::<_, String>(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn config_values_with_prefix(&self, prefix: &str) -> rusqlite::Result<Vec<String>> {
        let guard = self.conn.lock().unwrap();
        let mut stmt = guard
            .prepare("SELECT value FROM app_config WHERE key GLOB (? || '*') AND value != ''")?;
        let rows = stmt.query_map(params![prefix], |row| row.get(0))?;
        rows.collect()
    }

    #[cfg(target_os = "linux")]
    pub fn compare_pty(&self, id: uuid::Uuid, old: &str, value: &str) -> bool {
        self.conn
            .lock()
            .unwrap()
            .execute(
                "UPDATE app_config SET value=? WHERE key=? AND value=?",
                params![value, format!("pty:{id}"), old],
            )
            .ok()
            == Some(1)
    }
    #[cfg(target_os = "linux")]
    pub fn update_pty(&self, id: uuid::Uuid, value: &str) -> bool {
        self.conn
            .lock()
            .unwrap()
            .execute(
                "UPDATE app_config SET value=? WHERE key=?",
                params![value, format!("pty:{id}")],
            )
            .ok()
            == Some(1)
    }
    /// 登记和回收均按完整旧值比较，过期宿主不能更新新一代登记。
    #[cfg(windows)]
    pub(crate) fn windows_registration(
        &self,
        key: &str,
        old: Option<&str>,
        new: Option<&str>,
    ) -> bool {
        let db = self.conn.lock().unwrap();
        let result = match (old, new) {
            (None, Some(value)) => db.execute(
                "INSERT INTO app_config(key,value) VALUES (?,?)",
                params![key, value],
            ),
            (Some(before), Some(value)) => db.execute(
                "UPDATE app_config SET value=? WHERE key=? AND value=?",
                params![value, key, before],
            ),
            (Some(before), None) => db.execute(
                "DELETE FROM app_config WHERE key=? AND value=?",
                params![key, before],
            ),
            _ => return false,
        };
        result.ok() == Some(1)
    }

    #[cfg(windows)]
    pub fn mirror_database(&self) -> Option<String> {
        self.conn
            .lock()
            .unwrap()
            .path()
            .filter(|p| !p.is_empty())
            .map(str::to_owned)
    }

    #[cfg(windows)]
    pub fn remove_mirror(&self, user: i64, id: &str, registration: &str) -> bool {
        self.conn
            .lock()
            .unwrap()
            .execute(
                "DELETE FROM app_config WHERE key=? AND value=?",
                params![format!("mirror:{user}:{id}"), registration],
            )
            .ok()
            == Some(1)
    }

    pub fn set_config(&self, key: &str, value: &str) {
        let guard = self.conn.lock().unwrap();
        let _ = guard.execute(
            "INSERT INTO app_config (key, value) VALUES (?, ?) ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        );
    }

    pub fn ensure_jwt_secret(&self) -> Vec<u8> {
        if let Ok(secret) = std::env::var("JWT_SECRET") {
            if !secret.is_empty() {
                return secret.into_bytes();
            }
        }
        if let Some(existing) = self.get_config("jwt_secret") {
            if !existing.is_empty() {
                return existing.into_bytes();
            }
        }
        let secret = random_b64url(48);
        self.set_config("jwt_secret", &secret);
        secret.into_bytes()
    }

    // ---- users ----------------------------------------------------------

    pub fn get_user_by_id(&self, id: i64) -> Option<User> {
        let guard = self.conn.lock().unwrap();
        guard
            .query_row(
                "SELECT id, username FROM users WHERE id = ?",
                params![id],
                |row| {
                    Ok(User {
                        id: row.get(0)?,
                        username: row.get(1)?,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Public user fields for `/api/auth/user`: `{id, username, created_at, last_login}`.
    pub fn get_user_public_row(&self, id: i64) -> Option<UserPublicRow> {
        let guard = self.conn.lock().unwrap();
        guard
            .query_row(
                "SELECT id, username, created_at, last_login FROM users WHERE id = ? AND is_active = 1",
                params![id],
                |row| {
                    Ok(UserPublicRow {
                        id: row.get(0)?,
                        username: row.get(1)?,
                        created_at: row.get(2)?,
                        last_login: row.get(3)?,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn get_first_user(&self) -> Option<User> {
        let guard = self.conn.lock().unwrap();
        guard
            .query_row(
                "SELECT id, username FROM users ORDER BY id ASC LIMIT 1",
                [],
                |row| {
                    Ok(User {
                        id: row.get(0)?,
                        username: row.get(1)?,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn create_user(&self, username: &str, password_hash: &str) -> Result<User, String> {
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "INSERT INTO users (username, password_hash) VALUES (?, ?)",
                params![username, password_hash],
            )
            .map_err(|e| e.to_string())?;
        Ok(User {
            id: guard.last_insert_rowid(),
            username: username.to_string(),
        })
    }

    pub fn ensure_owner_user(&self) -> User {
        if let Some(user) = self.get_first_user() {
            return user;
        }
        self.create_user("owner", "disabled:passkey-only")
            .unwrap_or(User {
                id: 1,
                username: "owner".into(),
            })
    }

    pub fn update_last_login(&self, user_id: i64) {
        let guard = self.conn.lock().unwrap();
        let _ = guard.execute(
            "UPDATE users SET last_login = CURRENT_TIMESTAMP WHERE id = ?",
            params![user_id],
        );
    }

    pub fn get_stored_locale(&self, user_id: i64) -> Option<String> {
        let guard = self.conn.lock().unwrap();
        guard
            .query_row(
                "SELECT locale FROM users WHERE id = ?",
                params![user_id],
                |row| row.get::<_, Option<String>>(0),
            )
            .optional()
            .ok()
            .flatten()
            .flatten()
    }

    pub fn get_locale(&self, user_id: i64) -> String {
        match self.get_stored_locale(user_id) {
            Some(locale) if locale == "en" || locale == "zh" => locale,
            _ => "en".into(),
        }
    }

    pub fn update_locale(&self, user_id: i64, locale: &str) {
        let guard = self.conn.lock().unwrap();
        let _ = guard.execute(
            "UPDATE users SET locale = ? WHERE id = ?",
            params![locale, user_id],
        );
    }

    // ---- token versions -------------------------------------------------

    fn token_version_key(user_id: i64) -> String {
        format!("auth_token_version:{user_id}")
    }

    pub fn get_token_version(&self, user_id: i64) -> i64 {
        let key = Self::token_version_key(user_id);
        if let Some(raw) = self.get_config(&key) {
            if let Ok(parsed) = raw.parse::<i64>() {
                if parsed >= 0 {
                    return parsed;
                }
            }
            self.set_config(&key, "0");
            return 0;
        }
        self.set_config(&key, "0");
        self.set_config("auth_token_version_schema", "1");
        0
    }

    pub fn session_version(&self, user: i64, device: Option<&str>) -> Option<i64> {
        let base = self.get_token_version(user);
        let Some(id) = device else { return Some(base) };
        let guard = self.conn.lock().unwrap();
        guard.query_row(
            "SELECT COALESCE((SELECT value FROM app_config WHERE key = ?), ?) FROM passkey_credentials WHERE id = ?",
            params![format!("device_version:{id}"), base.to_string(), id], |row| row.get::<_, String>(0)
        ).ok()?.parse().ok()
    }

    pub fn logout_device(&self, user: i64, device: Option<&str>) -> bool {
        let key = device
            .map(|id| format!("device_version:{id}"))
            .unwrap_or_else(|| Self::token_version_key(user));
        let Some(version) = self.session_version(user, device) else {
            return false;
        };
        self.conn.lock().unwrap().execute(
            "INSERT INTO app_config(key,value) VALUES (?,?) ON CONFLICT(key) DO UPDATE SET value = CAST(value AS INTEGER)+1",
            params![key, (version+1).to_string()]
        ).is_ok()
    }

    // ---- passkey credentials -------------------------------------------

    fn map_credential(row: &rusqlite::Row<'_>) -> rusqlite::Result<Credential> {
        let transports_raw: String = row.get(4)?;
        Ok(Credential {
            id: row.get(0)?,
            public_key: row.get(1)?,
            counter: row.get(2)?,
            device_name: row.get(3)?,
            transports: parse_transports(&transports_raw),
            created_at: row.get(5)?,
            last_used_at: row.get(6)?,
        })
    }

    pub fn list_credentials(&self) -> Vec<Credential> {
        let guard = self.conn.lock().unwrap();
        let mut stmt = match guard.prepare(
            "SELECT id, public_key, counter, device_name, transports, created_at, last_used_at FROM passkey_credentials ORDER BY created_at DESC",
        ) {
            Ok(stmt) => stmt,
            Err(_) => return Vec::new(),
        };
        let rows = stmt.query_map([], Self::map_credential);
        match rows {
            Ok(iter) => iter.filter_map(|r| r.ok()).collect(),
            Err(_) => Vec::new(),
        }
    }

    pub fn get_credential_by_id(&self, id: &str) -> Option<Credential> {
        let guard = self.conn.lock().unwrap();
        guard
            .query_row(
                "SELECT id, public_key, counter, device_name, transports, created_at, last_used_at FROM passkey_credentials WHERE id = ?",
                params![id],
                Self::map_credential,
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn update_credential_counter(&self, id: &str, counter: i64, now: i64) {
        let guard = self.conn.lock().unwrap();
        let _ = guard.execute(
            "UPDATE passkey_credentials SET counter = ?, last_used_at = ? WHERE id = ?",
            params![counter, now, id],
        );
    }

    /// Revokes a credential by exact id, or by unique id prefix (mirrors the
    /// original CLI-friendly revocation). `Err` carries the ambiguity message.
    pub fn revoke_credential(&self, id_or_prefix: &str) -> Result<Option<Credential>, String> {
        let trimmed = id_or_prefix.trim();
        if trimmed.is_empty() {
            return Ok(None);
        }
        let all = self.list_credentials();
        let target = match all.iter().find(|c| c.id == trimmed) {
            Some(exact) => Some(exact.clone()),
            None => {
                let matches: Vec<&Credential> =
                    all.iter().filter(|c| c.id.starts_with(trimmed)).collect();
                if matches.len() > 1 {
                    return Err(format!(
                        "Ambiguous credential ID prefix \"{trimmed}\" ({} matches).",
                        matches.len()
                    ));
                }
                matches.first().map(|c| (*c).clone())
            }
        };
        let Some(target) = target else {
            return Ok(None);
        };
        let guard = self.conn.lock().unwrap();
        let _ = guard.execute(
            "DELETE FROM passkey_credentials WHERE id = ?",
            params![target.id],
        );
        Ok(Some(target))
    }

    #[cfg(windows)]
    pub fn set_phone_pause(&self, paused: bool) -> rusqlite::Result<()> {
        let mut guard = self.conn.lock().unwrap();
        let tx = guard.transaction()?;
        if paused {
            // 无独立版本的设备继承用户版本；已登出过的设备单独推进。
            tx.execute_batch(
                "DELETE FROM auth_challenges;
                DELETE FROM pairing_tokens WHERE used=0;
                UPDATE app_config SET value=CAST(CAST(value AS INTEGER)+1 AS TEXT)
                 WHERE key GLOB 'device_version:*';
                INSERT INTO app_config(key,value)
                 SELECT 'auth_token_version:'||id,'1' FROM users WHERE true
                 ON CONFLICT(key) DO UPDATE SET value=CAST(CAST(value AS INTEGER)+1 AS TEXT);",
            )?;
        }
        tx.execute(
            "INSERT INTO app_config(key,value) VALUES('windows_phone_paused',?)
             ON CONFLICT(key) DO UPDATE SET value=excluded.value",
            [if paused { "1" } else { "0" }],
        )?;
        tx.commit()
    }

    #[cfg(windows)]
    pub fn revoke_exact(&self, id: &str) -> bool {
        self.conn
            .lock()
            .unwrap()
            .execute("DELETE FROM passkey_credentials WHERE id=?", [id])
            .ok()
            == Some(1)
    }

    // ---- pairing and challenges ----------------------------------------

    pub fn create_pairing_token(&self, ttl_ms: i64) -> (String, String, i64) {
        let now = now_ms();
        self.purge_expired(now);
        let code = random_b64url(32);
        let hash = hash_pairing_code(&code);
        let expires_at = now + ttl_ms;
        let guard = self.conn.lock().unwrap();
        let _ = guard.execute(
            "INSERT INTO pairing_tokens (token_hash, expires_at, used, created_at) VALUES (?, ?, 0, ?)",
            params![hash, expires_at, now],
        );
        (code, hash, expires_at)
    }

    #[cfg(windows)]
    pub(crate) fn cancel_pairing(&self, hash: &str) -> rusqlite::Result<()> {
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction()?;
        tx.execute(
            "DELETE FROM pairing_tokens WHERE token_hash=? AND used=0",
            [hash],
        )?;
        tx.execute(
            "DELETE FROM auth_challenges WHERE pairing_token_hash=?",
            [hash],
        )?;
        tx.commit()
    }

    pub fn purge_expired(&self, now: i64) {
        let guard = self.conn.lock().unwrap();
        let _ = guard.execute(
            "DELETE FROM auth_challenges WHERE expires_at <= ?",
            params![now],
        );
        let _ = guard.execute(
            "DELETE FROM pairing_tokens WHERE expires_at <= ? AND used = 1",
            params![now - 60 * 60 * 1000],
        );
    }

    pub fn verify_pairing_code(&self, code: &str, now: i64) -> PairingCheck {
        let trimmed = code.trim();
        if trimmed.len() < 16 || trimmed.len() > 256 {
            return PairingCheck {
                valid: false,
                token_hash: None,
                expires_at: None,
                reason: Some("missing_or_invalid"),
            };
        }
        let hash = hash_pairing_code(trimmed);
        let guard = self.conn.lock().unwrap();
        let row: Option<(i64, i64)> = guard
            .query_row(
                "SELECT expires_at, used FROM pairing_tokens WHERE token_hash = ?",
                params![hash],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .ok()
            .flatten();
        match row {
            None => PairingCheck {
                valid: false,
                token_hash: None,
                expires_at: None,
                reason: Some("missing_or_invalid"),
            },
            Some((expires_at, used)) if used != 0 => PairingCheck {
                valid: false,
                token_hash: Some(hash),
                expires_at: Some(expires_at),
                reason: Some("already_used"),
            },
            Some((expires_at, _)) if expires_at <= now => PairingCheck {
                valid: false,
                token_hash: Some(hash),
                expires_at: Some(expires_at),
                reason: Some("expired"),
            },
            Some((expires_at, _)) => PairingCheck {
                valid: true,
                token_hash: Some(hash),
                expires_at: Some(expires_at),
                reason: None,
            },
        }
    }

    pub fn save_challenge(
        &self,
        challenge: &str,
        flow: &str,
        pairing_token_hash: Option<&str>,
        ttl_ms: i64,
    ) {
        let now = now_ms();
        self.purge_expired(now);
        let guard = self.conn.lock().unwrap();
        let _ = guard.execute(
            "INSERT OR REPLACE INTO auth_challenges (challenge, flow, pairing_token_hash, expires_at, created_at) VALUES (?, ?, ?, ?, ?)",
            params![challenge, flow, pairing_token_hash, now + ttl_ms, now],
        );
    }

    pub fn consume_challenge(
        &self,
        challenge: &str,
        expected_flow: &str,
        now: i64,
    ) -> Option<ConsumedChallenge> {
        let challenge = challenge.trim();
        if challenge.is_empty() {
            return None;
        }
        let guard = self.conn.lock().unwrap();
        let row: Option<(String, String, Option<String>, i64, i64)> = guard
            .query_row(
                "SELECT challenge, flow, pairing_token_hash, expires_at, created_at FROM auth_challenges WHERE challenge = ?",
                params![challenge],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?, row.get(4)?)),
            )
            .optional()
            .ok()
            .flatten();
        let _ = guard.execute(
            "DELETE FROM auth_challenges WHERE challenge = ?",
            params![challenge],
        );
        let _ = guard.execute(
            "DELETE FROM auth_challenges WHERE expires_at <= ?",
            params![now],
        );
        let (_challenge, flow, pairing_token_hash, expires_at, _created_at) = row?;
        if flow != expected_flow || expires_at <= now {
            return None;
        }
        Some(ConsumedChallenge { pairing_token_hash })
    }

    pub fn consume_pairing_token_and_create_credential(
        &self,
        code: &str,
        id: &str,
        public_key: &[u8],
        counter: i64,
        device_name: &str,
        transports: &[String],
    ) -> Result<Credential, String> {
        let token_hash = hash_pairing_code(code);
        let safe_name = {
            let trimmed = device_name.trim();
            let cut: String = trimmed.chars().take(120).collect();
            if cut.is_empty() {
                "Mobile Device".to_string()
            } else {
                cut
            }
        };
        let transports_json = serde_json::to_string(transports).unwrap_or_else(|_| "[]".into());
        let mut guard = self.conn.lock().unwrap();
        let tx = guard.transaction().map_err(|e| e.to_string())?;
        let row: Option<(i64, i64)> = tx
            .query_row(
                "SELECT expires_at, used FROM pairing_tokens WHERE token_hash = ?",
                params![token_hash],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .map_err(|e| e.to_string())?;
        let now = now_ms();
        let Some((expires_at, used)) = row else {
            return Err("Invalid, expired, or already-used pairing code.".into());
        };
        if used != 0 || expires_at <= now {
            return Err("Invalid, expired, or already-used pairing code.".into());
        }
        tx.execute(
            "UPDATE pairing_tokens SET used = 1 WHERE token_hash = ?",
            params![token_hash],
        )
        .map_err(|e| e.to_string())?;
        tx.execute(
            "INSERT INTO passkey_credentials (id, public_key, counter, device_name, transports, created_at, last_used_at) VALUES (?, ?, ?, ?, ?, ?, ?)",
            params![id, public_key, counter, safe_name, transports_json, now, now],
        )
        .map_err(|e| e.to_string())?;
        tx.commit().map_err(|e| e.to_string())?;
        Ok(Credential {
            id: id.to_string(),
            public_key: public_key.to_vec(),
            counter,
            device_name: safe_name,
            transports: transports.to_vec(),
            created_at: now,
            last_used_at: now,
        })
    }

    // ---- notification preferences --------------------------------------

    pub fn default_preferences() -> Value {
        json!({
            "channels": { "inApp": false, "webPush": false, "sound": true },
            "events": { "actionRequired": true, "stop": true, "liveStop": false, "error": true, "statusAlerts": true }
        })
    }

    pub fn normalize_preferences(value: &Value) -> Value {
        let source = value.as_object();
        let channels = source
            .and_then(|s| s.get("channels"))
            .and_then(|v| v.as_object());
        let events = source
            .and_then(|s| s.get("events"))
            .and_then(|v| v.as_object());
        let mut out_channels = Map::new();
        if let Some(channels) = channels {
            for (key, val) in channels {
                if !matches!(key.as_str(), "inApp" | "webPush" | "desktop" | "sound") {
                    if let Some(b) = val.as_bool() {
                        out_channels.insert(key.clone(), Value::Bool(b));
                    }
                }
            }
        }
        out_channels.insert(
            "inApp".into(),
            Value::Bool(
                channels
                    .and_then(|c| c.get("inApp"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
            ),
        );
        out_channels.insert(
            "webPush".into(),
            Value::Bool(
                channels
                    .and_then(|c| c.get("webPush"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(false),
            ),
        );
        out_channels.insert(
            "sound".into(),
            Value::Bool(
                channels
                    .and_then(|c| c.get("sound"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
            ),
        );
        let mut out_events = Map::new();
        out_events.insert(
            "actionRequired".into(),
            Value::Bool(
                events
                    .and_then(|e| e.get("actionRequired"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
            ),
        );
        out_events.insert(
            "stop".into(),
            Value::Bool(
                events
                    .and_then(|e| e.get("stop"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
            ),
        );
        out_events.insert("liveStop".into(), Value::Bool(false));
        out_events.insert(
            "error".into(),
            Value::Bool(
                events
                    .and_then(|e| e.get("error"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
            ),
        );
        out_events.insert(
            "statusAlerts".into(),
            Value::Bool(
                events
                    .and_then(|e| e.get("statusAlerts"))
                    .and_then(|v| v.as_bool())
                    .unwrap_or(true),
            ),
        );
        json!({ "channels": Value::Object(out_channels), "events": Value::Object(out_events) })
    }

    pub fn get_preferences(&self, user_id: i64) -> Value {
        let stored: Option<String> = {
            let guard = self.conn.lock().unwrap();
            guard
                .query_row(
                    "SELECT preferences_json FROM user_notification_preferences WHERE user_id = ?",
                    params![user_id],
                    |row| row.get(0),
                )
                .optional()
                .ok()
                .flatten()
        };
        match stored {
            Some(raw) => match serde_json::from_str::<Value>(&raw) {
                Ok(value) => Self::normalize_preferences(&value),
                Err(_) => Self::default_preferences(),
            },
            None => {
                let defaults = Self::default_preferences();
                self.save_preferences(user_id, &defaults);
                defaults
            }
        }
    }

    pub fn save_preferences(&self, user_id: i64, preferences: &Value) {
        let normalized = Self::normalize_preferences(preferences);
        let raw = serde_json::to_string(&normalized).unwrap_or_else(|_| "{}".into());
        let guard = self.conn.lock().unwrap();
        let _ = guard.execute(
            "INSERT INTO user_notification_preferences (user_id, preferences_json, updated_at) VALUES (?, ?, CURRENT_TIMESTAMP) ON CONFLICT(user_id) DO UPDATE SET preferences_json = excluded.preferences_json, updated_at = CURRENT_TIMESTAMP",
            params![user_id, raw],
        );
    }

    pub fn merge_preferences(&self, user_id: i64, patch: &Value) -> Value {
        let current = self.get_preferences(user_id);
        let mut merged = current.as_object().cloned().unwrap_or_default();
        if let Some(patch_obj) = patch.as_object() {
            for (key, value) in patch_obj {
                if key == "channels" || key == "events" {
                    let mut base = merged
                        .get(key)
                        .and_then(|v| v.as_object())
                        .cloned()
                        .unwrap_or_default();
                    if let Some(sub) = value.as_object() {
                        for (k, v) in sub {
                            base.insert(k.clone(), v.clone());
                        }
                    }
                    merged.insert(key.clone(), Value::Object(base));
                } else {
                    merged.insert(key.clone(), value.clone());
                }
            }
        }
        let normalized = Self::normalize_preferences(&Value::Object(merged));
        self.save_preferences(user_id, &normalized);
        normalized
    }

    // ---- push subscriptions --------------------------------------------

    pub fn get_vapid_keys(&self) -> (String, String) {
        let guard = self.conn.lock().unwrap();
        let existing: Option<(String, String)> = {
            guard
                .query_row(
                    "SELECT public_key, private_key FROM vapid_keys ORDER BY id DESC LIMIT 1",
                    [],
                    |row| Ok((row.get(0)?, row.get(1)?)),
                )
                .optional()
                .ok()
                .flatten()
        };
        if let Some(keys) = existing {
            return keys;
        }
        let (public_key, private_key) = generate_vapid_keys();
        let _ = guard.execute(
            "INSERT INTO vapid_keys (public_key, private_key) VALUES (?, ?)",
            params![public_key, private_key],
        );
        (public_key, private_key)
    }

    pub fn push_subscription_endpoints(&self, user_id: i64) -> Vec<String> {
        let guard = self.conn.lock().unwrap();
        let mut stmt =
            match guard.prepare("SELECT endpoint FROM push_subscriptions JOIN push_devices USING(endpoint) WHERE user_id = ?") {
                Ok(s) => s,
                Err(_) => return Vec::new(),
            };
        let rows = stmt.query_map(params![user_id], |row| row.get::<_, String>(0));
        match rows {
            Ok(iter) => iter.filter_map(|r| r.ok()).collect(),
            Err(_) => Vec::new(),
        }
    }

    pub fn has_push_device(&self, user: i64, device: Option<&str>, version: i64) -> bool {
        self.conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM push_subscriptions JOIN push_devices USING(endpoint)
             WHERE user_id=? AND credential_id=? AND device_version=?)",
                params![user, device, version],
                |r| r.get(0),
            )
            .unwrap_or(false)
    }

    pub fn owns_push_endpoint(
        &self,
        user: i64,
        device: Option<&str>,
        version: i64,
        endpoint: &str,
    ) -> bool {
        self.conn
            .lock()
            .unwrap()
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM push_subscriptions JOIN push_devices USING(endpoint)
             WHERE user_id=? AND credential_id=? AND device_version=? AND endpoint=?)",
                params![user, device, version, endpoint],
                |r| r.get(0),
            )
            .unwrap_or(false)
    }

    pub fn unsubscribe_device(
        &self,
        user: i64,
        device: Option<&str>,
        version: i64,
        endpoint: &str,
    ) {
        let _ = self.conn.lock().unwrap().execute(
            "DELETE FROM push_subscriptions WHERE user_id=? AND endpoint=? AND endpoint IN
             (SELECT endpoint FROM push_devices WHERE credential_id=? AND device_version=?)",
            params![user, endpoint, device, version],
        );
    }

    pub fn push_users(&self) -> Vec<i64> {
        let conn = self.conn.lock().unwrap();
        let Ok(mut query) = conn.prepare(
            "SELECT DISTINCT user_id FROM push_subscriptions JOIN push_devices USING(endpoint)",
        ) else {
            return vec![];
        };
        let Ok(rows) = query.query_map([], |row| row.get(0)) else {
            return vec![];
        };
        rows.flatten().collect()
    }

    pub fn push_keys(&self, user: i64, endpoint: &str) -> Option<(String, String)> {
        let (key,auth,device,version):(String,String,String,i64) = self.conn.lock().unwrap().query_row(
            "SELECT keys_p256dh,keys_auth,credential_id,device_version FROM push_subscriptions JOIN push_devices USING(endpoint) WHERE user_id=? AND endpoint=?",
            params![user,endpoint], |row|Ok((row.get(0)?,row.get(1)?,row.get(2)?,row.get(3)?))
        ).ok()?;
        (self.session_version(user, Some(&device)) == Some(version)).then_some((key, auth))
    }

    pub fn create_push_subscription(
        &self,
        user_id: i64,
        device: Option<&str>,
        version: i64,
        endpoint: &str,
        p256dh: &str,
        auth: &str,
    ) -> Result<(), &'static str> {
        let device = device.ok_or("missing_device")?;
        let mut conn = self.conn.lock().unwrap();
        let tx = conn.transaction().map_err(|_| "storage_error")?;
        let owner: Option<i64> = tx
            .query_row(
                "SELECT user_id FROM push_subscriptions WHERE endpoint=?",
                [endpoint],
                |r| r.get(0),
            )
            .optional()
            .map_err(|_| "storage_error")?;
        if owner.is_some_and(|id| id != user_id) {
            return Err("endpoint_owned_by_another_user");
        }
        let count:i64=tx.query_row("SELECT count(*) FROM push_subscriptions JOIN push_devices USING(endpoint) WHERE user_id=? AND endpoint<>?",params![user_id,endpoint],|r|r.get(0)).map_err(|_|"storage_error")?;
        if count >= 32 {
            return Err("too_many_devices");
        }
        tx.execute(
            "INSERT INTO push_subscriptions(user_id,endpoint,keys_p256dh,keys_auth) VALUES (?,?,?,?)
             ON CONFLICT(endpoint) DO UPDATE SET keys_p256dh=excluded.keys_p256dh,keys_auth=excluded.keys_auth",
            params![user_id,endpoint,p256dh,auth]
        ).map_err(|_|"storage_error")?;
        tx.execute(
            "INSERT OR REPLACE INTO push_devices(endpoint,credential_id,device_version) VALUES(?,?,?)",
            params![endpoint,device,version],
        ).map_err(|_|"storage_error")?;
        tx.commit().map_err(|_| "storage_error")
    }

    pub fn delete_push_subscription_for_user(&self, user_id: i64, endpoint: &str) {
        let guard = self.conn.lock().unwrap();
        let _ = guard.execute(
            "DELETE FROM push_subscriptions WHERE user_id = ? AND endpoint = ?",
            params![user_id, endpoint],
        );
    }

    // ---- completion notification targets --------------------------------

    pub fn set_completion_watch(
        &self,
        user_id: i64,
        alias: &str,
        watched: bool,
        expected_revision: i64,
        mutation_id: &str,
    ) -> Result<(bool, i64, Option<i64>), &'static str> {
        // returns (revision_conflict, new_revision, Option<current_revision>)
        let guard = self.conn.lock().unwrap();
        let row: Option<(i64, i64, Option<String>)> = guard
            .query_row(
                "SELECT watched, revision, last_mutation_id FROM completion_notification_targets WHERE user_id = ? AND alias = ?",
                params![user_id, alias],
                |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)),
            )
            .optional()
            .ok()
            .flatten();
        let Some((_, revision, last_mutation)) = row else {
            return Err("not_found");
        };
        if last_mutation.as_deref() == Some(mutation_id) {
            return Ok((false, revision, Some(revision)));
        }
        if revision != expected_revision {
            return Ok((true, revision, Some(revision)));
        }
        let next = revision + 1;
        let _ = guard.execute(
            "UPDATE completion_notification_targets SET watched = ?, revision = ?, last_mutation_id = ?, updated_at = ? WHERE user_id = ? AND alias = ?",
            params![if watched { 1 } else { 0 }, next, mutation_id, now_ms(), user_id, alias],
        );
        Ok((false, next, Some(next)))
    }

    pub fn get_completion_target(&self, user_id: i64, alias: &str) -> Option<Value> {
        let guard = self.conn.lock().unwrap();
        guard
            .query_row(
                "SELECT watched, revision FROM completion_notification_targets WHERE user_id = ? AND alias = ?",
                params![user_id, alias],
                |row| {
                    let watched: i64 = row.get(0)?;
                    let revision: i64 = row.get(1)?;
                    Ok(json!({ "alias": alias, "watched": watched != 0, "revision": revision }))
                },
            )
            .optional()
            .ok()
            .flatten()
    }

    // ---- diagnostics ----------------------------------------------------

    pub fn append_viewport_events(&self, batch: &Value, received: i64) -> Result<(), String> {
        let events = batch
            .get("events")
            .and_then(|v| v.as_array())
            .cloned()
            .unwrap_or_default();
        let device = batch.get("device").and_then(|v| v.as_str()).unwrap_or("");
        let run = batch.get("run").and_then(|v| v.as_str()).unwrap_or("");
        let version = batch.get("version").and_then(|v| v.as_str()).unwrap_or("");
        let ios = batch.get("ios").and_then(|v| v.as_str()).unwrap_or("");
        let standalone = if batch
            .get("standalone")
            .and_then(|v| v.as_bool())
            .unwrap_or(false)
        {
            1
        } else {
            0
        };
        let mut guard = self.conn.lock().unwrap();
        let tx = guard.transaction().map_err(|e| e.to_string())?;
        for event in events {
            let seq = event.get("seq").and_then(|v| v.as_i64()).unwrap_or(0);
            let at = event.get("at").and_then(|v| v.as_i64()).unwrap_or(0);
            let name = event.get("event").and_then(|v| v.as_str()).unwrap_or("");
            tx.execute(
                "INSERT OR IGNORE INTO viewport_events (received, device, run, seq, at, version, ios, standalone, event) VALUES (?, ?, ?, ?, ?, ?, ?, ?, ?)",
                params![received, device, run, seq, at, version, ios, standalone, name],
            )
            .map_err(|e| e.to_string())?;
        }
        tx.commit().map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn diagnostic_report(
        &self,
        action: &str,
        cutoff: i64,
        id: Option<i64>,
    ) -> Result<Vec<String>, String> {
        let conn = self.conn.lock().map_err(|_| "Database unavailable")?;
        let (sql, param) = match action {
            "summary" => ("SELECT json_object('event',event,'count',count(*)) FROM viewport_events WHERE received >= ? GROUP BY event ORDER BY event", cutoff),
            "list" => ("SELECT json_object('id',id,'received',received,'event',event,'version',version) FROM viewport_events WHERE received >= ? ORDER BY received DESC", cutoff),
            "inspect" => ("SELECT json_object('id',id,'received',received,'seq',seq,'at',at,'version',version,'ios',ios,'standalone',standalone,'event',event) FROM viewport_events WHERE id = ?", id.ok_or("Expected a positive event id")?),
            "clear" => {
                let count = conn.execute("DELETE FROM viewport_events", []).map_err(|e| e.to_string())?;
                return Ok(vec![format!("Removed {count} events.")]);
            }
            _ => return Err("Usage: jmux diagnostics summary | list | inspect <id> | clear --yes".into()),
        };
        let mut stmt = conn.prepare(sql).map_err(|e| e.to_string())?;
        let rows = stmt
            .query_map([param], |row| row.get(0))
            .map_err(|e| e.to_string())?;
        rows.collect::<Result<Vec<String>, _>>()
            .map_err(|e| e.to_string())
    }

    pub fn prune_viewport_events(&self, retain_ms: i64) -> usize {
        let cutoff = now_ms() - retain_ms;
        let guard = self.conn.lock().unwrap();
        guard
            .execute(
                "DELETE FROM viewport_events WHERE received < ?",
                params![cutoff],
            )
            .unwrap_or(0)
    }
}

impl Db {
    pub fn ensure_completion_target(&self, user_id: i64, alias: &str, watched: bool) -> Value {
        let guard = self.conn.lock().unwrap();
        let _ = guard.execute(
            "INSERT OR IGNORE INTO completion_notification_targets (user_id, alias, watched, revision, updated_at) VALUES (?, ?, ?, 0, ?)",
            params![user_id, alias, if watched { 1 } else { 0 }, now_ms()],
        );
        guard
            .query_row(
                "SELECT watched, revision FROM completion_notification_targets WHERE user_id = ? AND alias = ?",
                params![user_id, alias],
                |row| {
                    let watched: i64 = row.get(0)?;
                    let revision: i64 = row.get(1)?;
                    Ok(json!({ "alias": alias, "watched": watched != 0, "revision": revision }))
                },
            )
            .optional()
            .ok()
            .flatten()
            .unwrap_or_else(|| json!({ "alias": alias, "watched": watched, "revision": 0 }))
    }

    pub fn is_completion_web_push_setup_required(&self, user_id: i64) -> bool {
        let guard = self.conn.lock().unwrap();
        let row: Option<i64> = guard
            .query_row(
                "SELECT consent_configured FROM completion_notification_policy WHERE user_id = ?",
                params![user_id],
                |row| row.get(0),
            )
            .optional()
            .ok()
            .flatten();
        !matches!(row, Some(v) if v != 0)
    }

    pub fn completion_global_paused(&self, user_id: i64) -> bool {
        let guard = self.conn.lock().unwrap();
        let row: Option<(i64, i64)> = guard
            .query_row(
                "SELECT desired_web_push, enforcement_enabled FROM completion_notification_policy WHERE user_id = ?",
                params![user_id],
                |row| Ok((row.get(0)?, row.get(1)?)),
            )
            .optional()
            .ok()
            .flatten();
        match row {
            Some((desired, enforcement)) => desired == 0 || enforcement == 0,
            None => true,
        }
    }

    pub fn set_web_push_consent(&self, user_id: i64, desired: bool, consent: bool) {
        let guard = self.conn.lock().unwrap();
        let _ = guard.execute(
            "INSERT INTO completion_notification_policy (user_id, desired_web_push, consent_configured, enforcement_enabled) VALUES (?, ?, ?, 1) \
             ON CONFLICT(user_id) DO UPDATE SET desired_web_push = excluded.desired_web_push, \
             consent_configured = CASE WHEN excluded.consent_configured = 1 THEN 1 ELSE completion_notification_policy.consent_configured END",
            params![user_id, if desired { 1 } else { 0 }, if consent { 1 } else { 0 }],
        );
    }
}

fn generate_vapid_keys() -> (String, String) {
    use p256::elliptic_curve::sec1::ToEncodedPoint;
    let secret = p256::SecretKey::random(&mut rand::rngs::OsRng);
    let public = secret.public_key().to_encoded_point(false);
    let public_b64 = b64url_encode(public.as_bytes());
    let private_b64 = b64url_encode(&secret.to_bytes());
    (public_b64, private_b64)
}
