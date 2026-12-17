use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use lugide_finder::{
    DirectoryProvider, FileProvider, FinderItem, FinderKind, FinderSession, SearchProvider,
    StaticProvider,
};

static TEMP_COUNTER: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let sequence = TEMP_COUNTER.fetch_add(1, Ordering::Relaxed);
        let nanos = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|duration| duration.as_nanos())
            .unwrap_or(0);
        let path = std::env::temp_dir().join(format!(
            "lugide-finder-test-{}-{}-{}-{}",
            label,
            std::process::id(),
            nanos,
            sequence
        ));
        fs::create_dir_all(&path).expect("create temp dir");
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn write(&self, relative: &str, contents: &str) {
        let path = self.path.join(relative);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent");
        }
        fs::write(path, contents).expect("write fixture");
    }

    fn mkdir(&self, relative: &str) {
        fs::create_dir_all(self.path.join(relative)).expect("create fixture dir");
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn item(title: &str, kind: FinderKind) -> FinderItem {
    FinderItem::new(
        format!("id:{title}"),
        title,
        String::new(),
        Some(PathBuf::from(title)),
        kind,
    )
}

fn wait_until<F>(session: &mut FinderSession, mut predicate: F) -> bool
where
    F: FnMut(&FinderSession) -> bool,
{
    let deadline = Instant::now() + Duration::from_secs(5);
    loop {
        session.poll();
        if predicate(session) {
            return true;
        }
        if Instant::now() >= deadline {
            return false;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
}

#[test]
fn file_provider_respects_hidden_gitignore_and_max_items() {
    let dir = TempDir::new("files");
    dir.write("visible.txt", "v");
    dir.write(".hidden.txt", "h");
    dir.write(".gitignore", "*.log\nignored_dir/\n");
    dir.write("ignored.log", "ignored");
    dir.write("ignored_dir/inside.txt", "ignored");
    dir.write("src/main.rs", "fn main() {}");
    dir.mkdir(".hidden_dir");
    dir.write(".hidden_dir/secret.txt", "secret");

    let cancel = AtomicBool::new(false);
    let provider = FileProvider::new(dir.path());
    let items = provider.collect(&cancel);
    let titles: Vec<String> = items.iter().map(|i| i.title.clone()).collect();
    assert!(titles.iter().any(|title| title == "visible.txt"));
    assert!(titles.iter().any(|title| title == "src/main.rs"));
    assert!(!titles.iter().any(|title| title == ".hidden.txt"));
    assert!(!titles.iter().any(|title| title == "ignored.log"));
    assert!(!titles.iter().any(|title| title.contains("ignored_dir")));
    assert!(items.iter().all(|item| item.kind == FinderKind::Files));

    let include_hidden = FileProvider::new(dir.path()).hidden(true);
    let hidden_titles: Vec<String> = include_hidden
        .collect(&cancel)
        .into_iter()
        .map(|item| item.title)
        .collect();
    assert!(hidden_titles.iter().any(|title| title == ".hidden.txt"));

    let no_gitignore = FileProvider::new(dir.path()).respect_gitignore(false);
    let all_titles: Vec<String> = no_gitignore
        .collect(&cancel)
        .into_iter()
        .map(|item| item.title)
        .collect();
    assert!(all_titles.iter().any(|title| title == "ignored.log"));

    let bounded = FileProvider::new(dir.path()).max_items(2);
    assert_eq!(bounded.collect(&cancel).len(), 2);

    let cancelled = AtomicBool::new(true);
    assert!(provider.collect(&cancelled).is_empty());
}

#[test]
fn directory_provider_lists_directories_with_hidden_handling() {
    let dir = TempDir::new("dirs");
    dir.mkdir("alpha");
    dir.mkdir("beta/sub");
    dir.mkdir(".hidden_dir");
    dir.write("file.txt", "x");

    let cancel = AtomicBool::new(false);
    let provider = DirectoryProvider::new(dir.path());
    let items = provider.collect(&cancel);
    let titles: Vec<String> = items.iter().map(|i| i.title.clone()).collect();
    assert!(titles.iter().any(|title| title == "alpha"));
    assert!(titles.iter().any(|title| title == "beta"));
    assert!(titles.iter().any(|title| title == "beta/sub"));
    assert!(!titles.iter().any(|title| title == "file.txt"));
    assert!(!titles.iter().any(|title| title == ".hidden_dir"));
    assert!(items
        .iter()
        .all(|item| item.kind == FinderKind::Directories && item.path.is_some()));

    let with_hidden = DirectoryProvider::new(dir.path()).hidden(true);
    let hidden_titles: Vec<String> = with_hidden
        .collect(&cancel)
        .into_iter()
        .map(|item| item.title)
        .collect();
    assert!(hidden_titles.iter().any(|title| title == ".hidden_dir"));
}

#[test]
fn static_provider_empty_query_order_and_query_ranking() {
    let items = vec![
        item("unrelated.md", FinderKind::Buffers),
        item("main.rs", FinderKind::Buffers),
        item("m-a-i-n.txt", FinderKind::Buffers),
        item("café.txt", FinderKind::Buffers),
    ];
    let mut session = FinderSession::new(Box::new(StaticProvider::new(items.clone())));
    assert!(wait_until(&mut session, |s| {
        !s.is_loading() && s.results().len() == items.len()
    }));
    let titles: Vec<&str> = session
        .results()
        .iter()
        .map(|m| m.item.title.as_str())
        .collect();
    assert_eq!(
        titles,
        vec!["unrelated.md", "main.rs", "m-a-i-n.txt", "café.txt"]
    );
    assert!(session
        .results()
        .iter()
        .all(|m| m.indices.is_empty() && m.score == 0));

    session.set_query("main");
    assert!(wait_until(&mut session, |s| {
        !s.is_loading() && s.results().first().map(|m| m.item.title.as_str()) == Some("main.rs")
    }));
    let first = &session.results()[0];
    assert_eq!(first.item.title, "main.rs");
    assert!(first.score > 0);
    let highlighted: String = first
        .indices
        .iter()
        .filter_map(|index| first.item.title.chars().nth(*index as usize))
        .collect();
    assert_eq!(highlighted, "main");
    assert!(!session
        .results()
        .iter()
        .any(|m| m.item.title == "unrelated.md"));

    session.set_query("");
    assert!(wait_until(&mut session, |s| {
        s.results().len() == items.len() && s.results()[0].item.title == "unrelated.md"
    }));
}

#[test]
fn unicode_queries_and_highlight_indices_are_char_based() {
    let items = vec![
        item("café.txt", FinderKind::Files),
        item("naïve.md", FinderKind::Files),
        item("日本語.txt", FinderKind::Files),
        item("plain.txt", FinderKind::Files),
    ];
    let mut session = FinderSession::new(Box::new(StaticProvider::new(items)));
    assert!(wait_until(&mut session, |s| s.results().len() == 4));

    session.set_query("é");
    assert!(wait_until(&mut session, |s| {
        s.results().first().map(|m| m.item.title.as_str()) == Some("café.txt")
    }));
    let matched = &session.results()[0];
    assert_eq!(matched.indices, vec![3]);
    assert_eq!(matched.item.title.chars().nth(3), Some('é'));

    session.set_query("日本");
    assert!(wait_until(&mut session, |s| {
        s.results().first().map(|m| m.item.title.as_str()) == Some("日本語.txt")
    }));
    let matched = &session.results()[0];
    let chars: Vec<char> = matched
        .indices
        .iter()
        .filter_map(|index| matched.item.title.chars().nth(*index as usize))
        .collect();
    assert_eq!(chars, vec!['日', '本']);
}

struct SlowProvider {
    started: Arc<AtomicBool>,
    iterations: Arc<AtomicUsize>,
}

impl SearchProvider for SlowProvider {
    fn collect(&self, cancel: &AtomicBool) -> Vec<FinderItem> {
        self.started.store(true, Ordering::SeqCst);
        let mut items = Vec::new();
        for index in 0..1_000_000usize {
            if cancel.load(Ordering::SeqCst) {
                break;
            }
            self.iterations.fetch_add(1, Ordering::Relaxed);
            if index < 10_000 {
                items.push(item(&format!("slow-{index}.txt"), FinderKind::Files));
            }
            std::thread::yield_now();
        }
        items
    }
}

#[test]
fn cancellation_and_drop_do_not_hang() {
    let started = Arc::new(AtomicBool::new(false));
    let iterations = Arc::new(AtomicUsize::new(0));
    let provider = SlowProvider {
        started: Arc::clone(&started),
        iterations: Arc::clone(&iterations),
    };
    let mut session = FinderSession::new(Box::new(provider));
    let start_deadline = Instant::now() + Duration::from_secs(2);
    while !started.load(Ordering::SeqCst) && Instant::now() < start_deadline {
        session.poll();
        std::thread::sleep(Duration::from_millis(1));
    }
    assert!(started.load(Ordering::SeqCst));
    session.cancel();
    let drop_start = Instant::now();
    drop(session);
    assert!(drop_start.elapsed() < Duration::from_secs(2));
    let after = iterations.load(Ordering::Relaxed);
    assert!(
        after < 1_000_000,
        "provider should observe cancellation, ran {after} iterations"
    );
}

struct DelayedProvider {
    cancel_observed: Arc<AtomicBool>,
}

impl SearchProvider for DelayedProvider {
    fn collect(&self, cancel: &AtomicBool) -> Vec<FinderItem> {
        for _ in 0..100 {
            if cancel.load(Ordering::SeqCst) {
                self.cancel_observed.store(true, Ordering::SeqCst);
                return Vec::new();
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        vec![item("delayed.txt", FinderKind::Files)]
    }
}

#[test]
fn constructor_and_query_updates_are_nonblocking_and_coalesce() {
    let observed = Arc::new(AtomicBool::new(false));
    let start = Instant::now();
    let mut session = FinderSession::new(Box::new(DelayedProvider {
        cancel_observed: Arc::clone(&observed),
    }));
    assert!(
        start.elapsed() < Duration::from_millis(200),
        "new() must return before collection completes"
    );
    assert!(session.is_loading());

    let query_start = Instant::now();
    session.set_query("d");
    session.set_query("de");
    session.set_query("del");
    assert!(query_start.elapsed() < Duration::from_millis(100));
    let changed = session.poll();
    let _ = changed;
    assert!(session.results().is_empty() || session.is_loading());

    drop(session);
    assert!(observed.load(Ordering::SeqCst), "drop must cancel provider");
}

#[test]
fn many_static_items_are_ranked_asynchronously() {
    let mut items = Vec::with_capacity(20_000);
    for index in 0..20_000usize {
        items.push(item(
            &format!("src/module_{index:05}/file_{index:05}.rs"),
            FinderKind::Files,
        ));
    }
    items.push(item("src/target_match.rs", FinderKind::Files));
    let start = Instant::now();
    let mut session = FinderSession::new(Box::new(StaticProvider::new(items)));
    assert!(start.elapsed() < Duration::from_millis(500));
    assert!(session.results().is_empty());

    let query_start = Instant::now();
    session.set_query("target_match");
    assert!(query_start.elapsed() < Duration::from_millis(100));

    assert!(wait_until(&mut session, |s| {
        !s.is_loading()
            && s.results().first().map(|m| m.item.title.as_str()) == Some("src/target_match.rs")
    }));
    assert!(!session.is_loading());

    session.set_query("file_199");
    assert!(wait_until(&mut session, |s| {
        !s.is_loading() && !s.results().is_empty() && s.results()[0].item.title.contains("file_199")
    }));
}
