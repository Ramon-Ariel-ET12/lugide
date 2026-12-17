use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use crate::engine::compute_matches;
use crate::provider::SearchProvider;
use crate::types::FinderMatch;

/// Default maximum number of ranked matches exposed by a session.
pub const DEFAULT_RESULT_LIMIT: usize = 200;

struct SharedState {
    query: String,
    generation: u64,
    version: u64,
    results: Vec<FinderMatch>,
    loading: bool,
    canceled: bool,
}

/// Asynchronous fuzzy-finder session. `new` returns immediately; collection and
/// matching happen on a named worker thread. The UI thread polls with
/// `poll`, which only clones the bounded result snapshot when its version
/// changed.
pub struct FinderSession {
    cancel: Arc<AtomicBool>,
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    worker: Option<JoinHandle<()>>,
    results: Vec<FinderMatch>,
    seen_version: u64,
}

/// Alias for callers that prefer the shorter name.
pub type Finder = FinderSession;

impl FinderSession {
    pub fn new(provider: Box<dyn SearchProvider>) -> Self {
        Self::with_limit(provider, DEFAULT_RESULT_LIMIT)
    }

    pub fn with_limit(provider: Box<dyn SearchProvider>, limit: usize) -> Self {
        let cancel = Arc::new(AtomicBool::new(false));
        let shared = Arc::new((
            Mutex::new(SharedState {
                query: String::new(),
                generation: 0,
                version: 0,
                results: Vec::new(),
                loading: true,
                canceled: false,
            }),
            Condvar::new(),
        ));

        let worker_cancel = Arc::clone(&cancel);
        let worker_shared = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("lugide-finder-worker".to_string())
            .spawn(move || worker_loop(provider, worker_cancel, worker_shared, limit))
            .expect("spawn finder worker thread");

        Self {
            cancel,
            shared,
            worker: Some(worker),
            results: Vec::new(),
            seen_version: 0,
        }
    }

    /// Update the fuzzy query. Coalesces to the latest query and returns
    /// without waiting for matching.
    pub fn set_query(&mut self, query: &str) {
        let (lock, condition) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|err| err.into_inner());
        if state.canceled || self.cancel.load(Ordering::SeqCst) {
            return;
        }
        if state.query == query {
            return;
        }
        state.query.clear();
        state.query.push_str(query);
        state.generation = state.generation.wrapping_add(1);
        state.loading = true;
        // Never expose results for a previous query while the new query is
        // being matched; bumping the version lets `poll` observe the clear.
        state.results.clear();
        state.version = state.version.wrapping_add(1);
        condition.notify_all();
    }

    /// Process background work and return true when the displayed result
    /// snapshot changed.
    pub fn poll(&mut self) -> bool {
        let (lock, _) = &*self.shared;
        let state = lock.lock().unwrap_or_else(|err| err.into_inner());
        if state.version != self.seen_version {
            self.results = state.results.clone();
            self.seen_version = state.version;
            true
        } else {
            false
        }
    }

    pub fn results(&self) -> &[FinderMatch] {
        &self.results
    }

    pub fn is_loading(&self) -> bool {
        let (lock, _) = &*self.shared;
        let state = lock.lock().unwrap_or_else(|err| err.into_inner());
        state.loading
    }

    /// Abort background collection/matching. Already published results remain
    /// readable; further queries are ignored.
    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::SeqCst);
        let (lock, condition) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|err| err.into_inner());
        state.canceled = true;
        state.loading = false;
        condition.notify_all();
    }
}

impl Drop for FinderSession {
    fn drop(&mut self) {
        self.cancel();
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn worker_loop(
    provider: Box<dyn SearchProvider>,
    cancel: Arc<AtomicBool>,
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    limit: usize,
) {
    let items = provider.collect(&cancel);
    let mut last_generation = u64::MAX;

    loop {
        if cancel.load(Ordering::SeqCst) {
            break;
        }

        let next = {
            let (lock, condition) = &*shared;
            let mut state = lock.lock().unwrap_or_else(|err| err.into_inner());
            loop {
                if cancel.load(Ordering::SeqCst) || state.canceled {
                    break None;
                }
                if state.generation != last_generation {
                    last_generation = state.generation;
                    state.loading = true;
                    break Some((state.query.clone(), state.generation));
                }
                let (next_state, _timeout) = condition
                    .wait_timeout(state, Duration::from_millis(20))
                    .unwrap_or_else(|err| err.into_inner());
                state = next_state;
            }
        };

        let Some((query, generation)) = next else {
            break;
        };

        let computed = compute_matches(&items, &query, limit, &cancel, || {
            let (lock, _) = &*shared;
            let state = lock.lock().unwrap_or_else(|err| err.into_inner());
            state.generation != generation || state.canceled
        });

        let Some(results) = computed else {
            if cancel.load(Ordering::SeqCst) {
                break;
            }
            continue;
        };

        if cancel.load(Ordering::SeqCst) {
            break;
        }

        let (lock, _) = &*shared;
        let mut state = lock.lock().unwrap_or_else(|err| err.into_inner());
        if state.generation == generation && !state.canceled {
            state.results = results;
            state.version = state.version.wrapping_add(1);
            state.loading = false;
        }
    }

    let (lock, _) = &*shared;
    let mut state = lock.lock().unwrap_or_else(|err| err.into_inner());
    state.loading = false;
    if cancel.load(Ordering::SeqCst) {
        state.canceled = true;
    }
}
