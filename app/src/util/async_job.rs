//! Reusable single-worker background job runner with latest-key coalescing
//! and panic-safe recovery.
//!
//! Replaces hand-rolled `Arc<Mutex<Option<...>>>` + per-request
//! `std::thread::spawn` patterns in viewer systems.

use std::sync::{Arc, Condvar, Mutex};

type Task<V> = Box<dyn FnOnce() -> V + Send + 'static>;

struct Shared<K, V> {
    /// Latest queued job waiting to be started (replaces older unstarted jobs).
    queued: Option<(K, Task<V>)>,
    /// Key currently executing on the worker thread, if any.
    running: Option<K>,
    /// Latest finished job result (`None` if not yet collected or empty).
    done: Option<(K, V)>,
    /// Incremented on `clear()` so an in-flight job started earlier drops its result.
    generation: u64,
    /// Set on `Drop` so the worker thread exits cleanly.
    shutdown: bool,
}

/// Persistent single-worker background job slot with latest-key coalescing.
pub(crate) struct AsyncJob<K, V> {
    name: &'static str,
    shared: Arc<(Mutex<Shared<K, V>>, Condvar)>,
    spawned: bool,
}

impl<K: PartialEq + Clone + Send + 'static, V: Send + 'static> AsyncJob<K, V> {
    /// Create a job runner; the worker thread spawns lazily on the first `submit`.
    pub(crate) fn new(name: &'static str) -> Self {
        AsyncJob {
            name,
            shared: Arc::new((
                Mutex::new(Shared { queued: None, running: None, done: None, generation: 0, shutdown: false }),
                Condvar::new(),
            )),
            spawned: false,
        }
    }

    fn ensure_worker(&mut self) {
        if self.spawned {
            return;
        }
        self.spawned = true;
        let shared = self.shared.clone();
        let name = self.name;
        std::thread::Builder::new()
            .name(name.into())
            .spawn(move || worker_loop(shared))
            .expect("spawn async_job worker");
    }

    /// Queue `task` for `key`. If the same `key` is already running or queued,
    /// this is a no-op; if a different unstarted job is queued, it is replaced
    /// so the worker always runs the newest request next.
    pub(crate) fn submit(&mut self, key: K, task: impl FnOnce() -> V + Send + 'static) {
        self.ensure_worker();
        let (lock, cv) = &*self.shared;
        let Ok(mut s) = lock.lock() else { return };
        if s.running.as_ref() == Some(&key) || s.queued.as_ref().is_some_and(|(k, _)| k == &key) {
            return;
        }
        s.queued = Some((key, Box::new(task)));
        cv.notify_one();
    }

    /// Take the latest completed `(key, value)` if ready (non-blocking).
    pub(crate) fn poll(&mut self) -> Option<(K, V)> {
        let (lock, _) = &*self.shared;
        lock.lock().ok().and_then(|mut s| s.done.take())
    }

    /// Whether a job is currently running or queued.
    #[allow(dead_code)]
    pub(crate) fn is_busy(&self) -> bool {
        let (lock, _) = &*self.shared;
        lock.lock().is_ok_and(|s| s.running.is_some() || s.queued.is_some())
    }

    /// Discard any queued unstarted job, any uncollected result, and any
    /// currently in-flight job's eventual output.
    pub(crate) fn clear(&mut self) {
        let (lock, _) = &*self.shared;
        if let Ok(mut s) = lock.lock() {
            s.generation = s.generation.wrapping_add(1);
            s.queued = None;
            s.done = None;
        }
    }
}

impl<K, V> Drop for AsyncJob<K, V> {
    fn drop(&mut self) {
        let (lock, cv) = &*self.shared;
        if let Ok(mut s) = lock.lock() {
            s.shutdown = true;
            s.queued = None;
            cv.notify_one();
        }
    }
}

fn worker_loop<K: Send + 'static, V: Send + 'static>(shared: Arc<(Mutex<Shared<K, V>>, Condvar)>) {
    let (lock, cv) = &*shared;
    loop {
        let (generation, task) = {
            let Ok(mut s) = lock.lock() else { return };
            while s.queued.is_none() && !s.shutdown {
                let Ok(next) = cv.wait(s) else { return };
                s = next;
            }
            if s.shutdown {
                return;
            }
            let (key, task) = s.queued.take().expect("queued present");
            s.running = Some(key);
            (s.generation, task)
        };
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(task));
        let Ok(mut s) = lock.lock() else { return };
        let finished_key = s.running.take();
        if let (Ok(value), Some(k)) = (result, finished_key)
            && !s.shutdown
            && s.generation == generation
        {
            // Keep the latest completed value (if a newer job was queued while
            // this ran, the worker loop immediately continues to run it).
            s.done = Some((k, value));
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Barrier};
    use std::time::{Duration, Instant};

    use super::AsyncJob;

    fn wait_result<K: PartialEq + Clone + Send + 'static, V: Send + 'static>(job: &mut AsyncJob<K, V>) -> (K, V) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(res) = job.poll() {
                return res;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        panic!("timed out waiting for AsyncJob result");
    }

    #[test]
    fn runs_and_returns_result() {
        let mut job = AsyncJob::new("test-basic");
        job.submit(1u32, || 42usize);
        assert_eq!(wait_result(&mut job), (1, 42));
        assert!(!job.is_busy());
    }

    #[test]
    fn coalesces_queued_keys_to_latest() {
        let mut job = AsyncJob::new("test-coalesce");
        let started = Arc::new(Barrier::new(2));
        let release = Arc::new(Barrier::new(2));
        let s1 = started.clone();
        let r1 = release.clone();
        job.submit(1u32, move || {
            s1.wait();
            r1.wait();
            10u32
        });
        // Wait until key 1 is actively running on the worker.
        started.wait();
        // Queue 2, then overwrite with 3 before key 1 finishes.
        job.submit(2u32, || 20u32);
        job.submit(3u32, || 30u32);
        release.wait();

        // Collect results until key 3 arrives; key 2 must never run.
        let mut seen = Vec::new();
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Some(res) = job.poll() {
                seen.push(res);
                if res.0 == 3 {
                    break;
                }
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        assert!(seen.contains(&(3, 30)), "expected key 3, got {seen:?}");
        assert!(!seen.iter().any(|(k, _)| *k == 2), "stale key 2 should have been coalesced: {seen:?}");
    }

    #[test]
    fn recovers_from_panicking_task() {
        let mut job = AsyncJob::new("test-panic");
        job.submit(1u32, || -> u32 { panic!("boom") });
        // Wait for panic to settle and worker to go idle.
        let deadline = Instant::now() + Duration::from_secs(5);
        while job.is_busy() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(2));
        }
        assert_eq!(job.poll(), None);
        // Subsequent jobs still work on the same worker thread.
        job.submit(2u32, || 99u32);
        assert_eq!(wait_result(&mut job), (2, 99));
    }
}
