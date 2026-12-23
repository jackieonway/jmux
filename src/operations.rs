//! Shared per-target serialization and bounded, in-process replay suppression.
use crate::errors::AppError;
use serde_json::Value;
use sha2::{Digest, Sha256};
use std::{
    collections::HashMap,
    future::Future,
    sync::Mutex,
    time::{Duration, Instant},
};
use tokio::sync::Semaphore;

type Result = std::result::Result<Value, AppError>;
type Key = (String, uuid::Uuid);
struct Entry {
    digest: [u8; 32],
    finished: Option<(Instant, Result)>,
}
pub struct Operations {
    records: Mutex<HashMap<Key, Entry>>,
    queue: Semaphore,
    lock: tokio::sync::Mutex<()>,
}
impl Default for Operations {
    fn default() -> Self {
        Self {
            records: Default::default(),
            queue: Semaphore::new(16),
            lock: Default::default(),
        }
    }
}
fn error(code: &str) -> AppError {
    AppError::new(409, code, "Check task state before sending again.")
}
struct Reservation<'a> {
    book: &'a Operations,
    key: Key,
    dispatched: bool,
}
impl Reservation<'_> {
    fn finish(&self, result: Result) {
        let mut all = self.book.records.lock().unwrap();
        if let Some(entry) = all.get_mut(&self.key) {
            if entry.finished.is_none() {
                entry.finished = Some((Instant::now(), result));
            }
        }
    }
}
impl Drop for Reservation<'_> {
    fn drop(&mut self) {
        if self.dispatched {
            self.finish(Err(error("OUTCOME_UNKNOWN")))
        } else {
            self.book.records.lock().unwrap().remove(&self.key);
        }
    }
}
impl Operations {
    pub async fn run<F: Future<Output = Result>>(
        &self,
        owner: &str,
        kind: &str,
        body: &Value,
        work: F,
    ) -> Result {
        let id = body["operationId"]
            .as_str()
            .and_then(|s| uuid::Uuid::parse_str(s).ok())
            .ok_or_else(|| AppError::new(400, "INVALID_OPERATION", "Missing operation ID."))?;
        let key = (owner.to_owned(), id);
        let mut digest = Sha256::new();
        digest.update(kind);
        digest.update([0]);
        digest.update(body.to_string());
        let digest: [u8; 32] = digest.finalize().into();
        let _permit = self
            .queue
            .try_acquire()
            .map_err(|_| crate::codex::runtime::busy())?;
        {
            let mut all = self.records.lock().unwrap();
            all.retain(|_, entry| {
                entry
                    .finished
                    .as_ref()
                    .is_none_or(|(at, _)| at.elapsed() < Duration::from_secs(600))
            });
            if let Some(prev) = all.get(&key) {
                if prev.digest != digest {
                    return Err(error("OPERATION_CONFLICT"));
                }
                return prev
                    .finished
                    .as_ref()
                    .map(|(_, r)| r.clone())
                    .unwrap_or_else(|| Err(error("OPERATION_PENDING")));
            }
            if all.len() >= 512 {
                return Err(crate::codex::runtime::busy());
            }
            all.insert(
                key.clone(),
                Entry {
                    digest,
                    finished: None,
                },
            );
        }
        let mut reservation = Reservation {
            book: self,
            key,
            dispatched: false,
        };
        let _lock = tokio::time::timeout(Duration::from_secs(15), self.lock.lock())
            .await
            .map_err(|_| crate::codex::runtime::busy())?;
        reservation.dispatched = true;
        let result = work.await.map_err(|e| match e.code.as_deref() {
            Some("CODEX_TIMEOUT" | "CODEX_OFFLINE") => error("OUTCOME_UNKNOWN"),
            _ => e,
        });
        reservation.finish(result.clone());
        result
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[tokio::test]
    async fn retries_and_cancellation() {
        let book = Operations::default();
        let mut input = json!({"operationId":uuid::Uuid::new_v4().to_string()});
        let calls = std::cell::Cell::new(0);
        for _ in 0..2 {
            book.run("a", "send", &input, async {
                calls.set(calls.get() + 1);
                Ok(Value::Null)
            })
            .await
            .unwrap();
        }
        assert_eq!(calls.get(), 1);
        input["different"] = json!(true);
        assert_eq!(
            book.run("a", "send", &input, async { panic!() })
                .await
                .unwrap_err()
                .code
                .as_deref(),
            Some("OPERATION_CONFLICT")
        );
        let delayed = book.run("b", "send", &input, std::future::pending());
        assert!(tokio::time::timeout(Duration::from_millis(5), delayed)
            .await
            .is_err());
        let result = book
            .run("b", "send", &input, async { panic!() })
            .await
            .unwrap_err();
        assert_eq!(result.code.as_deref(), Some("OUTCOME_UNKNOWN"));
    }
}
