// Shared by both socket endpoints. A permit lives until the upgraded task is dropped.
use std::{
    collections::HashMap,
    sync::{Arc, Mutex, Weak},
};
use tokio::sync::{watch, OwnedSemaphorePermit, Semaphore};

pub const FRAME: usize = 256 * 1024;
const TOTAL: usize = 64;
const PER_DEVICE: usize = 8;

pub struct Registry {
    slots: Arc<Semaphore>,
    devices: Mutex<HashMap<String, Weak<Semaphore>>>,
    changed: watch::Sender<()>,
    // Serializes authorization + synchronous enqueue with device invalidation, never network waits.
    pub admission: std::sync::RwLock<()>,
}
impl Default for Registry {
    fn default() -> Self {
        Self {
            slots: Arc::new(Semaphore::new(TOTAL)),
            devices: Mutex::default(),
            changed: watch::channel(()).0,
            admission: Default::default(),
        }
    }
}
pub struct Lease {
    _total: OwnedSemaphorePermit,
    _device: OwnedSemaphorePermit,
    pub changed: watch::Receiver<()>,
}
impl Registry {
    #[cfg(test)]
    pub fn active(&self) -> usize {
        TOTAL - self.slots.available_permits()
    }
    pub fn acquire(&self, device: &str) -> Option<Lease> {
        let total = self.slots.clone().try_acquire_owned().ok()?;
        let mut devices = self.devices.lock().unwrap();
        devices.retain(|_, v| v.strong_count() > 0);
        let entry = devices.entry(device.into()).or_default();
        let slots = entry
            .upgrade()
            .unwrap_or_else(|| Arc::new(Semaphore::new(PER_DEVICE)));
        *entry = Arc::downgrade(&slots);
        Some(Lease {
            _total: total,
            _device: slots.try_acquire_owned().ok()?,
            changed: self.changed.subscribe(),
        })
    }
    pub fn invalidate(&self) {
        self.changed.send_replace(());
    }
}
#[test]
fn bounded_per_device() {
    let reg = Registry::default();
    let leases: Vec<_> = (0..PER_DEVICE).map(|_| reg.acquire("a").unwrap()).collect();
    assert!(reg.acquire("a").is_none());
    assert!(reg.acquire("b").is_some());
    drop(leases);
    for _ in 0..100 {
        assert!(reg.acquire("a").is_some());
    }
    assert_eq!(reg.slots.available_permits(), TOTAL);
}
