use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::SystemTime;

/// Disk LRU of decoded attachment parts (PLAN 7.20). Same file layout and eviction as the image cache.
pub struct PartCache {
    dir: PathBuf,
    cap_bytes: u64,
    evict_lock: Arc<Mutex<()>>,
}

impl PartCache {
    pub fn new(dir: PathBuf, cap_bytes: u64) -> anyhow::Result<Self> {
        std::fs::create_dir_all(&dir)?;
        Ok(Self { dir, cap_bytes, evict_lock: Arc::new(Mutex::new(())) })
    }

    /// Message ids are AUTOINCREMENT, but a rebuilt mail.db starts over, so the key also carries the message's date and size.
    pub fn key(message_id: i64, internal_date: Option<i64>, size: Option<i64>, section: &str) -> String {
        let id = format!("{message_id}:{}:{}:{section}", internal_date.unwrap_or(0), size.unwrap_or(0));
        Sha256::digest(id.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
    }

    pub async fn get(&self, key: &str) -> Option<Vec<u8>> {
        let path = self.dir.join(key);
        tokio::task::spawn_blocking(move || {
            let mut data = std::fs::read(&path).ok()?;
            let nl = data.iter().position(|&b| b == b'\n')?;
            if let Ok(f) = std::fs::OpenOptions::new().write(true).open(&path) {
                let _ = f.set_modified(SystemTime::now());
            }
            Some(data.split_off(nl + 1))
        })
        .await
        .ok()
        .flatten()
    }

    pub fn put(&self, key: String, mime: String, body: Vec<u8>) -> tokio::task::JoinHandle<()> {
        let (dir, cap, lock) = (self.dir.clone(), self.cap_bytes, self.evict_lock.clone());
        tokio::task::spawn_blocking(move || {
            let res = crate::proxy::store(&dir, &key, &mime, &body).and_then(|_| {
                let _g = lock.lock().unwrap_or_else(|e| e.into_inner());
                crate::proxy::evict(&dir, cap)
            });
            if let Err(e) = res {
                tracing::warn!("attachment cache write failed: {e}");
            }
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn round_trip_and_evict() {
        let dir = std::env::temp_dir().join(format!("relay-parts-{}", std::process::id()));
        let body = b"body\nwith newline".to_vec();
        let a = PartCache::key(1, Some(5), Some(9), "2");
        assert_ne!(a, PartCache::key(1, Some(6), Some(9), "2"));

        let big = PartCache::new(dir.clone(), 1 << 20).unwrap();
        assert!(big.get(&a).await.is_none());
        big.put(a.clone(), "image/png".into(), body.clone()).await.unwrap();
        assert_eq!(big.get(&a).await, Some(body.clone()));

        // Over the cap, so the least recently used entry goes. File mtimes use a coarse clock, so age `a` by hand.
        let old = SystemTime::now() - std::time::Duration::from_secs(60);
        std::fs::OpenOptions::new().write(true).open(dir.join(&a)).unwrap().set_modified(old).unwrap();
        let small = PartCache::new(dir.clone(), 40).unwrap();
        let b = PartCache::key(2, None, None, "1");
        small.put(b.clone(), "image/png".into(), body.clone()).await.unwrap();
        assert!(small.get(&a).await.is_none());
        assert_eq!(small.get(&b).await, Some(body));
        let _ = std::fs::remove_dir_all(&dir);
    }
}
