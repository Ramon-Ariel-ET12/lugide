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
    /// Cancellation flag for the in-flight query (set when the query changes
    /// or the session closes). Query-driven providers check this frequently.
    query_cancel: Option<Arc<AtomicBool>>,
    /// Query that produced the currently published results.
    published_query: String,
    /// Structured provider error for the latest query (e.g. invalid regex).
    query_error: Option<String>,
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
    results_query: String,
    query_error: Option<String>,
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
                query_cancel: None,
                published_query: String::new(),
                query_error: None,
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
            results_query: String::new(),
            query_error: None,
        }
    }

    /// Update the fuzzy query. Coalesces to the latest query and returns
    /// without waiting for matching. Previous results remain visible while the
    /// new query computes, but a result for an obsolete generation can never
    /// be published. The in-flight query is cancelled immediately.
    pub fn set_query(&mut self, query: &str) {
        let (lock, condition) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|err| err.into_inner());
        if state.canceled || self.cancel.load(Ordering::SeqCst) {
            return;
        }
        if state.query == query {
            return;
        }
        if let Some(previous) = state.query_cancel.take() {
            previous.store(true, Ordering::SeqCst);
        }
        state.query_cancel = Some(Arc::new(AtomicBool::new(false)));
        state.query.clear();
        state.query.push_str(query);
        state.generation = state.generation.wrapping_add(1);
        state.loading = true;
        state.query_error = None;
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
            self.results_query = state.published_query.clone();
            self.query_error = state.query_error.clone();
            self.seen_version = state.version;
            true
        } else {
            false
        }
    }

    pub fn results(&self) -> &[FinderMatch] {
        &self.results
    }

    pub fn published_query(&self) -> &str {
        &self.results_query
    }

    pub fn query_error(&self) -> Option<&str> {
        self.query_error.as_deref()
    }

    /// True when the published results belong to `query` and no newer query is
    /// still running. Used to prevent Enter from opening a stale result.
    pub fn results_are_current(&self, query: &str) -> bool {
        !self.is_loading() && self.results_query == query && self.query_error.is_none()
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
        if let Some(flag) = state.query_cancel.take() {
            flag.store(true, Ordering::SeqCst);
        }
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

fn publish(
    shared: &Arc<(Mutex<SharedState>, Condvar)>,
    generation: u64,
    query: String,
    results: Vec<FinderMatch>,
    error: Option<String>,
) {
    let (lock, _) = &**shared;
    let mut state = lock.lock().unwrap_or_else(|err| err.into_inner());
    if state.generation == generation && !state.canceled {
        state.results = results;
        state.published_query = query;
        state.query_error = error;
        state.version = state.version.wrapping_add(1);
        state.loading = false;
    }
}

fn worker_loop(
    provider: Box<dyn SearchProvider>,
    cancel: Arc<AtomicBool>,
    shared: Arc<(Mutex<SharedState>, Condvar)>,
    limit: usize,
) {
    let query_driven = provider.is_query_driven();
    let items = if query_driven {
        Vec::new()
    } else {
        provider.collect(&cancel)
    };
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
                    let query_cancel = state
                        .query_cancel
                        .clone()
                        .unwrap_or_else(|| Arc::new(AtomicBool::new(false)));
                    break Some((state.query.clone(), state.generation, query_cancel));
                }
                let (next_state, _timeout) = condition
                    .wait_timeout(state, Duration::from_millis(20))
                    .unwrap_or_else(|err| err.into_inner());
                state = next_state;
            }
        };

        let Some((query, generation, query_cancel)) = next else {
            break;
        };

        if query_driven {
            let result = provider.search_query_result(&query, &query_cancel);
            if cancel.load(Ordering::SeqCst) {
                break;
            }
            if query_cancel.load(Ordering::SeqCst) {
                continue;
            }
            match result {
                Ok(mut results) => {
                    results.truncate(limit);
                    publish(&shared, generation, query, results, None);
                }
                Err(err) => {
                    publish(&shared, generation, query, Vec::new(), Some(err));
                }
            }
        } else {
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
            publish(&shared, generation, query, results, None);
        }
    }

    let (lock, _) = &*shared;
    let mut state = lock.lock().unwrap_or_else(|err| err.into_inner());
    state.loading = false;
    if let Some(flag) = state.query_cancel.take() {
        flag.store(true, Ordering::SeqCst);
    }
    if cancel.load(Ordering::SeqCst) {
        state.canceled = true;
    }
}
