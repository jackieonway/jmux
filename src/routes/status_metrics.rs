//! 共用的主机状态协议。网卡标识只在内存中匹配，响应不含地址或名称。
use serde_json::{json, Value};
use std::{
    collections::BTreeMap,
    sync::Mutex,
    time::{Duration, Instant},
};

pub(crate) type Interfaces = BTreeMap<String, (u64, u64)>;

#[derive(Default)]
pub(crate) struct NetworkSampler {
    previous: Mutex<Option<(Instant, Interfaces)>>,
}

impl NetworkSampler {
    pub(crate) fn sample(&self, counters: Interfaces) -> Option<Value> {
        self.observe(Instant::now(), counters)
    }

    fn observe(&self, now: Instant, current: Interfaces) -> Option<Value> {
        let mut last = self.previous.lock().unwrap();
        if current.is_empty() {
            *last = None;
            return None;
        }
        // 同一秒内多个设备请求不能把采样间隔压缩到接近零。
        if last
            .as_ref()
            .is_some_and(|(at, _)| now.saturating_duration_since(*at) < Duration::from_millis(100))
        {
            return None;
        }
        let (at, previous) = last.replace((now, current))?;
        let (_, current) = last.as_ref()?;
        let elapsed = now.duration_since(at);
        if elapsed > Duration::from_secs(60) || previous.len() != current.len() {
            return None;
        }
        let (mut rx, mut tx) = (0u64, 0u64);
        for (id, &(incoming, outgoing)) in current {
            let &(a, b) = previous.get(id)?;
            rx = rx.checked_add(incoming.checked_sub(a)?)?;
            tx = tx.checked_add(outgoing.checked_sub(b)?)?;
        }
        Some(json!({
            "rxBytesPerSecond": rx as f64 / elapsed.as_secs_f64(),
            "txBytesPerSecond": tx as f64 / elapsed.as_secs_f64(),
        }))
    }
}

pub(super) fn terminals(active: Option<usize>) -> Value {
    json!({
        "active":active,
        "limit":super::providers::TERMINAL_LIMIT,
        "codex":crate::provider_cli::resolve("codex").is_some(),
        "claude":crate::provider_cli::resolve("claude").is_some(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn network_baselines_resets_and_stale_samples() {
        let sampler = NetworkSampler::default();
        let start = Instant::now();
        let at = |seconds, name: &str, a, b| {
            sampler.observe(
                start + Duration::from_secs(seconds),
                Interfaces::from([
                    (name.to_string(), (a, b)),
                    ("second".to_string(), (seconds * 100, seconds * 200)),
                ]),
            )
        };
        assert!(at(1, "first", 100, 200).is_none());
        assert_eq!(
            at(3, "first", 110, 216),
            Some(json!({"rxBytesPerSecond":105.0,"txBytesPerSecond":208.0}))
        );
        assert!(at(4, "first", 0, 216).is_none());
        assert!(at(5, "first", 15, 0).is_none());
        assert!(at(6, "new", 5000, 5000).is_none());
        assert!(at(67, "new", 5500, 5500).is_none());
        assert!(sampler
            .observe(start + Duration::from_secs(68), Interfaces::new())
            .is_none());
        assert!(at(69, "new", 6000, 6000).is_none());
        let idle = NetworkSampler::default();
        let counters = Interfaces::from([("idle".into(), (1, 2))]);
        assert!(idle.observe(start, counters.clone()).is_none());
        assert_eq!(
            idle.observe(start + Duration::from_secs(1), counters),
            Some(json!({"rxBytesPerSecond":0.0,"txBytesPerSecond":0.0}))
        );
    }
}
