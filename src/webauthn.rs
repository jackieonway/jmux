// SPDX-License-Identifier: MIT
//! WebAuthn (Passkey) option generation and verification.
//! Supports ES256 (COSE alg -7) with a minimal CBOR/COSE decoder; attestation
//! is accepted for `none` (and `packed` without certificate chains), matching
//! `attestationType: "none"` registration.

use axum::http::HeaderMap;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};

use crate::config::PRODUCT_NAME;
use crate::security::{
    is_forwarded_https, normalize_origin_string, parse_origin_string, single_header_string,
    ProxyTrust,
};
use crate::util::{b64url_decode, b64url_encode};

#[derive(Debug, Clone)]
pub struct RelyingPartyContext {
    pub rp_id: String,
    pub rp_name: String,
    pub expected_origin: String,
    pub env_configured: bool,
}

pub fn resolve_relying_party_context(
    headers: &HeaderMap,
    remote_address: Option<&str>,
    trust: &ProxyTrust,
) -> RelyingPartyContext {
    let configured_rp_id = std::env::var("RP_ID")
        .ok()
        .map(|v| v.trim().to_string())
        .filter(|v| !v.is_empty());
    let configured_origin = std::env::var("PUBLIC_ORIGIN")
        .ok()
        .and_then(|v| normalize_origin_string(Some(&v)));
    if let (Some(rp_id), Some(expected_origin)) =
        (configured_rp_id.clone(), configured_origin.clone())
    {
        return RelyingPartyContext {
            rp_id,
            rp_name: PRODUCT_NAME.to_string(),
            expected_origin,
            env_configured: true,
        };
    }

    let raw_host = single_header_string(headers, "x-forwarded-host")
        .or_else(|| single_header_string(headers, "host"))
        .unwrap_or_else(|| "localhost:3000".to_string());
    let first_host = raw_host.split(',').next().unwrap_or("").trim().to_string();
    let (hostname, host_with_port) = parse_host_pair(&first_host)
        .unwrap_or_else(|| ("localhost".into(), "localhost:3000".into()));
    let rp_id = configured_rp_id.unwrap_or(hostname);
    let origin_header = single_header_string(headers, "origin");
    let origin_from_header = normalize_origin_string(origin_header.as_deref());
    let scheme = if is_forwarded_https(remote_address, headers, trust) {
        "https"
    } else {
        "http"
    };
    let expected_origin = configured_origin.unwrap_or_else(|| {
        origin_from_header
            .or_else(|| {
                parse_origin_string(&format!("{scheme}://{host_with_port}")).map(|(o, _, _)| o)
            })
            .unwrap_or_else(|| format!("{scheme}://{host_with_port}"))
    });
    RelyingPartyContext {
        rp_id,
        rp_name: PRODUCT_NAME.to_string(),
        expected_origin,
        env_configured: false,
    }
}

fn parse_host_pair(host: &str) -> Option<(String, String)> {
    if host.is_empty() {
        return None;
    }
    let (hostname, port) = match host.rsplit_once(':') {
        Some((h, p)) if !h.ends_with(':') => (h, Some(p)),
        _ => (host, None),
    };
    let hostname = hostname.to_ascii_lowercase();
    if hostname.is_empty() {
        return None;
    }
    let with_port = match port {
        Some(p) if p.chars().all(|c| c.is_ascii_digit()) && !p.is_empty() => {
            format!("{hostname}:{p}")
        }
        _ => hostname.clone(),
    };
    Some((hostname, with_port))
}

pub fn infer_device_name_from_user_agent(user_agent: Option<&str>) -> String {
    let Some(ua) = user_agent.map(|s| s.trim()).filter(|s| !s.is_empty()) else {
        return "Mobile Passkey".to_string();
    };
    if ua.contains("iPhone") {
        "iPhone Passkey".into()
    } else if ua.contains("iPad") {
        "iPad Passkey".into()
    } else if ua.contains("Android") {
        "Android Passkey".into()
    } else if ua.contains("Macintosh") || ua.contains("Mac OS X") {
        "Mac Passkey".into()
    } else if ua.contains("Windows") {
        "Windows Passkey".into()
    } else if ua.contains("Linux") {
        "Linux Passkey".into()
    } else {
        "Browser Passkey".into()
    }
}

pub fn registration_options(
    rp_id: &str,
    rp_name: &str,
    owner_user_id: i64,
    existing: &[(String, Vec<String>)],
    challenge: &str,
) -> Value {
    let user_id = b64url_encode(format!("jmux-owner-{owner_user_id}").as_bytes());
    let exclude: Vec<Value> = existing
        .iter()
        .map(|(id, transports)| {
            let mut obj = json!({ "id": id, "type": "public-key" });
            if !transports.is_empty() {
                obj["transports"] = json!(transports);
            }
            obj
        })
        .collect();
    json!({
        "rp": { "name": rp_name, "id": rp_id },
        "user": { "id": user_id, "name": "owner@jmux", "displayName": "JMux Owner" },
        "challenge": challenge,
        "pubKeyCredParams": [
            { "alg": -7, "type": "public-key" },
            { "alg": -257, "type": "public-key" },
            { "alg": -8, "type": "public-key" }
        ],
        "timeout": 120000,
        "attestation": "none",
        "excludeCredentials": exclude,
        "authenticatorSelection": { "residentKey": "preferred", "userVerification": "required" }
    })
}

pub fn authentication_options(
    rp_id: &str,
    credentials: &[(String, Vec<String>)],
    challenge: &str,
) -> Value {
    let allow: Vec<Value> = credentials
        .iter()
        .map(|(id, transports)| {
            let mut obj = json!({ "id": id, "type": "public-key" });
            if !transports.is_empty() {
                obj["transports"] = json!(transports);
            }
            obj
        })
        .collect();
    json!({
        "challenge": challenge,
        "timeout": 120000,
        "rpId": rp_id,
        "allowCredentials": allow,
        "userVerification": "required"
    })
}

pub struct VerifiedRegistration {
    pub id: String,
    pub public_key: Vec<u8>,
    pub counter: i64,
    pub transports: Vec<String>,
}

pub type AuthResult<T> = Result<T, (u16, String)>;

fn err<T>(status: u16, message: &str) -> AuthResult<T> {
    Err((status, message.to_string()))
}

fn extract_client_data(client_data_json_b64: &str) -> AuthResult<(String, Value, Vec<u8>)> {
    let bytes = b64url_decode(client_data_json_b64)
        .map_err(|_| (400, "Malformed WebAuthn response.".into()))?;
    let value: Value =
        serde_json::from_slice(&bytes).map_err(|_| (400, "Malformed WebAuthn response.".into()))?;
    let challenge = value
        .get("challenge")
        .and_then(|v| v.as_str())
        .map(|s| s.to_string())
        .unwrap_or_default();
    Ok((challenge, value, bytes))
}

fn sha256(data: &[u8]) -> Vec<u8> {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hasher.finalize().to_vec()
}

pub fn verify_registration(
    response: &Value,
    expected_challenge: &str,
    expected_origin: &str,
    rp_id: &str,
) -> AuthResult<VerifiedRegistration> {
    let response_obj = response
        .get("response")
        .and_then(|v| v.as_object())
        .ok_or((400, "Malformed WebAuthn registration response.".to_string()))?;
    let client_data_b64 = response_obj
        .get("clientDataJSON")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if client_data_b64.is_empty() {
        return err(400, "Malformed WebAuthn registration response.");
    }
    let (challenge, client_data, client_bytes) = extract_client_data(client_data_b64)?;
    if client_data.get("type").and_then(|v| v.as_str()) != Some("webauthn.create") {
        return err(401, "Passkey signature verification failed.");
    }
    if challenge != expected_challenge {
        return err(401, "Passkey signature verification failed.");
    }
    let origin = client_data
        .get("origin")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if normalize_origin_string(Some(origin)).as_deref()
        != normalize_origin_string(Some(expected_origin)).as_deref()
    {
        return err(401, "Passkey signature verification failed.");
    }
    let att_obj_b64 = response_obj
        .get("attestationObject")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let att_bytes = b64url_decode(att_obj_b64)
        .map_err(|_| (401, "Passkey signature verification failed.".into()))?;
    let (att_value, _) = parse_cbor(&att_bytes)
        .map_err(|_| (401, "Passkey signature verification failed.".into()))?;
    let att_map = att_value
        .as_map()
        .ok_or((401, "Passkey signature verification failed.".to_string()))?;
    let fmt = att_map
        .iter()
        .find(|(k, _)| k.as_text() == Some("fmt"))
        .and_then(|(_, v)| v.as_text())
        .unwrap_or("");
    if !matches!(fmt, "none" | "packed" | "tpm" | "android-key" | "fido-u2f") {
        return err(401, "Passkey signature verification failed.");
    }
    let auth_data = att_map
        .iter()
        .find(|(k, _)| k.as_text() == Some("authData"))
        .and_then(|(_, v)| v.as_bytes())
        .ok_or((401, "Passkey signature verification failed.".to_string()))?;
    if auth_data.len() < 37 {
        return err(401, "Passkey signature verification failed.");
    }
    if auth_data[..32] != sha256(rp_id.as_bytes())[..] {
        return err(401, "Passkey signature verification failed.");
    }
    let flags = auth_data[32];
    if flags & 0x01 == 0 || flags & 0x04 == 0 || flags & 0x40 == 0 {
        return err(401, "Passkey signature verification failed.");
    }
    let counter = i64::from(u32::from_be_bytes([
        auth_data[33],
        auth_data[34],
        auth_data[35],
        auth_data[36],
    ]));
    if auth_data.len() < 55 {
        return err(401, "Passkey signature verification failed.");
    }
    let cred_len = u16::from_be_bytes([auth_data[53], auth_data[54]]) as usize;
    let cred_start = 55;
    let cred_end = cred_start + cred_len;
    if cred_end > auth_data.len() || cred_len == 0 {
        return err(401, "Passkey signature verification failed.");
    }
    let credential_id = b64url_encode(&auth_data[cred_start..cred_end]);
    let cose_key = auth_data[cred_end..].to_vec();
    if response.get("id").and_then(|v| v.as_str()) != Some(credential_id.as_str()) {
        return err(401, "Passkey signature verification failed.");
    }
    // Validate the embedded COSE key is parseable ES256 before persisting it.
    parse_cose_es256_key(&cose_key)
        .map_err(|_| (401, "Passkey signature verification failed.".to_string()))?;
    let _ = client_bytes;
    let transports: Vec<String> = response_obj
        .get("transports")
        .and_then(|v| v.as_array())
        .map(|arr| {
            arr.iter()
                .filter_map(|v| v.as_str().map(|s| s.to_string()))
                .collect()
        })
        .unwrap_or_default();
    Ok(VerifiedRegistration {
        id: credential_id,
        public_key: cose_key,
        counter: counter.max(0),
        transports,
    })
}

pub struct VerifiedAuthentication {
    pub new_counter: i64,
}

pub fn verify_authentication(
    response: &Value,
    expected_challenge: &str,
    expected_origin: &str,
    rp_id: &str,
    stored_public_key: &[u8],
    stored_counter: i64,
) -> AuthResult<VerifiedAuthentication> {
    let response_obj = response
        .get("response")
        .and_then(|v| v.as_object())
        .ok_or((
            400,
            "Malformed WebAuthn authentication response.".to_string(),
        ))?;
    let client_data_b64 = response_obj
        .get("clientDataJSON")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if client_data_b64.is_empty() {
        return err(400, "Malformed WebAuthn authentication response.");
    }
    let (challenge, client_data, client_bytes) = extract_client_data(client_data_b64)?;
    if client_data.get("type").and_then(|v| v.as_str()) != Some("webauthn.get") {
        return err(401, "Passkey authentication failed.");
    }
    if challenge != expected_challenge {
        return err(401, "Passkey authentication failed.");
    }
    let origin = client_data
        .get("origin")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    if normalize_origin_string(Some(origin)).as_deref()
        != normalize_origin_string(Some(expected_origin)).as_deref()
    {
        return err(401, "Passkey authentication failed.");
    }
    let auth_data_b64 = response_obj
        .get("authenticatorData")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let auth_data =
        b64url_decode(auth_data_b64).map_err(|_| (401, "Passkey authentication failed.".into()))?;
    if auth_data.len() < 37 {
        return err(401, "Passkey authentication failed.");
    }
    if auth_data[..32] != sha256(rp_id.as_bytes())[..] {
        return err(401, "Passkey authentication failed.");
    }
    let flags = auth_data[32];
    if flags & 0x01 == 0 || flags & 0x04 == 0 {
        return err(401, "Passkey authentication failed.");
    }
    let new_counter = i64::from(u32::from_be_bytes([
        auth_data[33],
        auth_data[34],
        auth_data[35],
        auth_data[36],
    ]));
    if stored_counter > 0 && new_counter <= stored_counter {
        return err(401, "Passkey authentication failed.");
    }
    let signature_b64 = response_obj
        .get("signature")
        .and_then(|v| v.as_str())
        .unwrap_or("");
    let signature_bytes =
        b64url_decode(signature_b64).map_err(|_| (401, "Passkey authentication failed.".into()))?;
    let key_bytes = parse_cose_es256_key(stored_public_key)
        .map_err(|_| (401, "Passkey authentication failed.".to_string()))?;
    let verifying_key = p256::ecdsa::VerifyingKey::from_sec1_bytes(&key_bytes)
        .map_err(|_| (401, "Passkey authentication failed.".to_string()))?;
    let signature = p256::ecdsa::Signature::from_der(&signature_bytes)
        .or_else(|_| p256::ecdsa::Signature::from_slice(&signature_bytes))
        .map_err(|_| (401, "Passkey authentication failed.".to_string()))?;
    let client_hash = sha256(&client_bytes);
    let mut signed = Vec::with_capacity(auth_data.len() + client_hash.len());
    signed.extend_from_slice(&auth_data);
    signed.extend_from_slice(&client_hash);
    use p256::ecdsa::signature::Verifier;
    verifying_key
        .verify(&signed, &signature)
        .map_err(|_| (401, "Passkey authentication failed.".to_string()))?;
    Ok(VerifiedAuthentication {
        new_counter: new_counter.max(0),
    })
}

/// Returns uncompressed SEC1 P-256 public key bytes (0x04 || x || y).
fn parse_cose_es256_key(cose: &[u8]) -> Result<Vec<u8>, String> {
    let (value, _) = parse_cbor(cose)?;
    let map = value.as_map().ok_or("COSE key is not a map")?;
    let get = |key: i64| -> Option<&CborValue> {
        map.iter()
            .find(|(k, _)| k.as_int() == Some(key))
            .map(|(_, v)| v)
    };
    let kty = get(1).and_then(|v| v.as_int()).unwrap_or(0);
    let alg = get(3).and_then(|v| v.as_int()).unwrap_or(0);
    if kty != 2 || alg != -7 {
        return Err("Unsupported COSE key (only ES256)".into());
    }
    let x = get(-2)
        .and_then(|v| v.as_bytes())
        .ok_or("COSE key missing x")?;
    let y = get(-3)
        .and_then(|v| v.as_bytes())
        .ok_or("COSE key missing y")?;
    if x.len() != 32 || y.len() != 32 {
        return Err("Unexpected P-256 coordinate size".into());
    }
    let mut out = Vec::with_capacity(65);
    out.push(0x04);
    out.extend_from_slice(x);
    out.extend_from_slice(y);
    Ok(out)
}

// ---------------------------------------------------------------------------
// Minimal CBOR decoder (RFC 8949 subset required by WebAuthn)
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
pub enum CborValue {
    Int(i64),
    Bytes(Vec<u8>),
    Text(String),
    // Payloads kept for a faithful CBOR data model; the verifier only reads
    // the specific attestation fields it needs, not array elements/flags.
    #[allow(dead_code)]
    Array(Vec<CborValue>),
    Map(Vec<(CborValue, CborValue)>),
    // Preserve decoded boolean values even when not needed for attestation.
    #[allow(dead_code)]
    Simple(bool),
    Null,
}

impl CborValue {
    pub fn as_int(&self) -> Option<i64> {
        match self {
            CborValue::Int(v) => Some(*v),
            _ => None,
        }
    }
    pub fn as_bytes(&self) -> Option<&[u8]> {
        match self {
            CborValue::Bytes(v) => Some(v),
            _ => None,
        }
    }
    pub fn as_text(&self) -> Option<&str> {
        match self {
            CborValue::Text(v) => Some(v),
            _ => None,
        }
    }
    pub fn as_map(&self) -> Option<&[(CborValue, CborValue)]> {
        match self {
            CborValue::Map(v) => Some(v),
            _ => None,
        }
    }
}

struct CborReader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl<'a> CborReader<'a> {
    fn read_byte(&mut self) -> Result<u8, String> {
        let b = *self.data.get(self.pos).ok_or("unexpected end of CBOR")?;
        self.pos += 1;
        Ok(b)
    }

    fn read_len(&mut self, additional: u8) -> Result<u64, String> {
        match additional {
            0..=23 => Ok(additional as u64),
            24 => Ok(self.read_byte()? as u64),
            25 => {
                let b = [self.read_byte()?, self.read_byte()?];
                Ok(u16::from_be_bytes(b) as u64)
            }
            26 => {
                let b = [
                    self.read_byte()?,
                    self.read_byte()?,
                    self.read_byte()?,
                    self.read_byte()?,
                ];
                Ok(u32::from_be_bytes(b) as u64)
            }
            27 => {
                let mut b = [0u8; 8];
                for item in &mut b {
                    *item = self.read_byte()?;
                }
                Ok(u64::from_be_bytes(b))
            }
            _ => Err("unsupported CBOR length".into()),
        }
    }

    fn read_slice(&mut self, len: u64) -> Result<Vec<u8>, String> {
        let len = len as usize;
        let end = self.pos.checked_add(len).ok_or("CBOR length overflow")?;
        if end > self.data.len() {
            return Err("unexpected end of CBOR".into());
        }
        let slice = self.data[self.pos..end].to_vec();
        self.pos = end;
        Ok(slice)
    }

    fn read_value(&mut self, depth: usize) -> Result<CborValue, String> {
        if depth > 16 {
            return Err("CBOR nesting too deep".into());
        }
        let initial = self.read_byte()?;
        let major = initial >> 5;
        let additional = initial & 0x1f;
        match major {
            0 => {
                let len = self.read_len(additional)?;
                Ok(CborValue::Int(len as i64))
            }
            1 => {
                let len = self.read_len(additional)?;
                Ok(CborValue::Int(-1 - len as i64))
            }
            2 => {
                let len = self.read_len(additional)?;
                Ok(CborValue::Bytes(self.read_slice(len)?))
            }
            3 => {
                let len = self.read_len(additional)?;
                let bytes = self.read_slice(len)?;
                Ok(CborValue::Text(String::from_utf8_lossy(&bytes).to_string()))
            }
            4 => {
                let len = self.read_len(additional)?;
                let mut items = Vec::new();
                for _ in 0..len {
                    items.push(self.read_value(depth + 1)?);
                }
                Ok(CborValue::Array(items))
            }
            5 => {
                let len = self.read_len(additional)?;
                let mut items = Vec::new();
                for _ in 0..len {
                    let key = self.read_value(depth + 1)?;
                    let value = self.read_value(depth + 1)?;
                    items.push((key, value));
                }
                Ok(CborValue::Map(items))
            }
            6 => {
                let _tag = self.read_len(additional)?;
                self.read_value(depth + 1)
            }
            7 => match additional {
                20 => Ok(CborValue::Simple(false)),
                21 => Ok(CborValue::Simple(true)),
                22 | 23 => Ok(CborValue::Null),
                24 => {
                    let _ = self.read_byte()?;
                    Ok(CborValue::Null)
                }
                25 => {
                    let _ = self.read_slice(2)?;
                    Ok(CborValue::Null)
                }
                26 => {
                    let _ = self.read_slice(4)?;
                    Ok(CborValue::Null)
                }
                27 => {
                    let _ = self.read_slice(8)?;
                    Ok(CborValue::Null)
                }
                _ => Ok(CborValue::Null),
            },
            _ => Err("unsupported CBOR major type".into()),
        }
    }
}

pub fn parse_cbor(data: &[u8]) -> Result<(CborValue, usize), String> {
    let mut reader = CborReader { data, pos: 0 };
    let value = reader.read_value(0)?;
    Ok((value, reader.pos))
}
