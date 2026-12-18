use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use lugide_finder::{
    format_path, load_preview, DirectoryProvider, FileProvider, FinderItem, FinderKind,
    FinderLocation, FinderSession, GitFilesProvider, GrepProvider, PathFormatContext,
    PreviewRequest, PreviewSession, PreviewStatus, SearchProvider, StaticProvider,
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
        !s.is_loading()
            && s.results().first().map(|m| m.item.title.as_str()) == Some("café.txt")
            && s.results()[0].indices == vec![3]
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

struct SlowQueryProvider {
    cancelled: Arc<AtomicBool>,
}

impl SearchProvider for SlowQueryProvider {
    fn collect(&self, _cancel: &AtomicBool) -> Vec<FinderItem> {
        Vec::new()
    }

    fn is_query_driven(&self) -> bool {
        true
    }

    fn search_query(&self, query: &str, cancel: &AtomicBool) -> Vec<lugide_finder::FinderMatch> {
        for _ in 0..200 {
            if cancel.load(Ordering::SeqCst) {
                self.cancelled.store(true, Ordering::SeqCst);
                return Vec::new();
            }
            std::thread::sleep(Duration::from_millis(3));
        }
        vec![lugide_finder::FinderMatch {
            item: item(query, FinderKind::Grep),
            score: 0,
            indices: Vec::new(),
            subtitle_indices: Vec::new(),
        }]
    }
}

#[test]
fn query_driven_search_cancels_obsolete_generation_and_never_publishes_stale_results() {
    let cancelled = Arc::new(AtomicBool::new(false));
    let mut session = FinderSession::new(Box::new(SlowQueryProvider {
        cancelled: Arc::clone(&cancelled),
    }));
    session.set_query("stale-query");
    std::thread::sleep(Duration::from_millis(20));
    session.set_query("fresh-query");
    assert!(wait_until(&mut session, |s| {
        !s.is_loading() && !s.results().is_empty() && s.results()[0].item.title == "fresh-query"
    }));
    assert!(!session
        .results()
        .iter()
        .any(|found| found.item.title == "stale-query"));
    assert!(
        cancelled.load(Ordering::SeqCst),
        "in-flight obsolete query must be cancelled when query changes"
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

#[test]
fn grep_provider_searches_live_with_smartcase_ignore_rules_bounds_and_highlight_indices() {
    let dir = TempDir::new("grep");
    dir.write(
        "src/main.rs",
        "fn main() {\n    let needle = 1;\n    let Needle = 2;\n}\n",
    );
    dir.write(".gitignore", "ignored.log\n");
    dir.write("ignored.log", "needle ignored\n");
    dir.write(".hidden.txt", "needle hidden\n");
    fs::write(dir.path().join("binary.bin"), b"needle\0binary").unwrap();
    let provider = GrepProvider::new(dir.path());
    let cancel = AtomicBool::new(false);
    let lower = provider.search_query("needle", &cancel);
    assert_eq!(lower.len(), 2, "one result per matching line: {lower:?}");
    for found in &lower {
        assert_eq!(found.item.title, "src/main.rs");
        assert_eq!(found.item.kind, FinderKind::Grep);
        assert!(found.item.path.is_some());
        assert!(found.item.location.is_some());
        assert!(
            found.item.subtitle.contains("needle")
                || found.item.subtitle.contains("Needle")
                || found.item.subtitle.to_ascii_lowercase().contains("needle")
        );
        assert!(!found.subtitle_indices.is_empty());
    }
    let upper = provider.search_query("Needle", &cancel);
    assert_eq!(upper.len(), 1, "smartcase uppercase restricts matches");
    assert!(upper[0]
        .item
        .subtitle
        .to_ascii_lowercase()
        .contains("needle"));
    assert!(lower.iter().all(|found| found.item.title != ".hidden.txt"));
    assert!(lower.iter().all(|found| found.item.title != "ignored.log"));
    assert!(lower.iter().all(|found| found.item.title != "binary.bin"));

    // Invalid regex and empty query yield no results without panicking.
    assert!(provider.search_query("(", &cancel).is_empty());
    assert!(provider.search_query("   ", &cancel).is_empty());

    // Bounded results and immediate cancellation.
    let bounded = GrepProvider::new(dir.path()).max_matches(1);
    assert_eq!(bounded.search_query("needle", &cancel).len(), 1);
    let cancelled = AtomicBool::new(true);
    assert!(provider.search_query("needle", &cancelled).is_empty());

    // Live query-driven session updates results as the query changes.
    let mut session = FinderSession::new(Box::new(GrepProvider::new(dir.path())));
    session.set_query("Needle");
    assert!(wait_until(&mut session, |s| {
        !s.is_loading()
            && s.results().len() == 1
            && s.results()[0]
                .item
                .subtitle
                .to_ascii_lowercase()
                .contains("needle")
    }));
    session.set_query("needle");
    assert!(wait_until(&mut session, |s| {
        !s.is_loading() && s.results().len() == 2
    }));
}

#[test]
fn preview_loads_bounded_content_syntax_and_match_focus() {
    let dir = TempDir::new("preview");
    dir.write(
        "src/lib.rs",
        "fn main() {\n    let alpha = 1;\n    let needle = alpha + 1;\n    println!(\"{needle}\");\n}\n",
    );
    let cancel = AtomicBool::new(false);
    let request = PreviewRequest::file(dir.path().join("src/lib.rs"))
        .with_location(FinderLocation::new(2, 8))
        .with_query("needle", true)
        .with_context_lines(1);
    let document = load_preview(&request, &cancel);
    assert_eq!(document.status, PreviewStatus::Ready);
    assert!(document.focused_line.is_some());
    assert_eq!(document.lines[document.focused_line.unwrap()].number, 3);
    let focus = &document.lines[document.focused_line.unwrap()];
    assert!(focus.is_focus);
    assert!(focus.text.contains("needle"));
    assert!(!focus.matches.is_empty());
    assert_eq!(focus.matches[0], (8, 14));
    assert_eq!(document.selected_match, Some((8, 14)));
    assert!(focus
        .syntax
        .iter()
        .any(|span| span.group == lugide_syntax::HighlightGroup::Keyword));

    // CRLF normalization and multiline context.
    dir.write("crlf.txt", "one\r\ntwo\r\nthree\r\n");
    let crlf = load_preview(&PreviewRequest::file(dir.path().join("crlf.txt")), &cancel);
    assert!(!crlf.lines.iter().any(|line| line.text.contains('\r')));
    assert!(crlf.lines.iter().any(|line| line.text == "two"));

    // Binary, missing, directory, empty, and bounded line windows.
    fs::write(dir.path().join("blob.bin"), b"abc\0def").unwrap();
    let binary = load_preview(&PreviewRequest::file(dir.path().join("blob.bin")), &cancel);
    assert_eq!(binary.status, PreviewStatus::Binary);
    let missing = load_preview(
        &PreviewRequest::file(dir.path().join("missing.txt")),
        &cancel,
    );
    assert_eq!(missing.status, PreviewStatus::Missing);
    dir.write("empty.txt", "");
    assert_eq!(
        load_preview(&PreviewRequest::file(dir.path().join("empty.txt")), &cancel).status,
        PreviewStatus::Empty
    );
    dir.write(
        "many.txt",
        &(0..50).map(|i| format!("line {i}\n")).collect::<String>(),
    );
    let bounded = load_preview(
        &PreviewRequest::file(dir.path().join("many.txt")).with_max_lines(5),
        &cancel,
    );
    assert_eq!(bounded.lines.len(), 5);
    assert!(bounded.truncated);
    assert!(bounded.total_lines >= 50);

    // Open/unsaved buffer snapshot takes precedence and is bounded by max_bytes.
    let snapshot = PreviewRequest::buffer("fn edited() {}\nsecond\n", None).with_max_lines(1);
    let snapshot_doc = load_preview(&snapshot, &cancel);
    assert_eq!(snapshot_doc.lines.len(), 1);
    assert!(snapshot_doc.lines[0].text.contains("edited"));
    assert!(snapshot_doc.truncated);
}

#[test]
fn preview_session_is_latest_wins_and_nonblocking() {
    let dir = TempDir::new("preview-session");
    dir.write("a.txt", &"a\n".repeat(200));
    dir.write("b.txt", "fn selected_b() {}\n");
    let mut session = PreviewSession::new();
    session.request(PreviewRequest::file(dir.path().join("a.txt")));
    session.request(PreviewRequest::file(dir.path().join("b.txt")));
    let deadline = Instant::now() + Duration::from_secs(5);
    let mut matched = false;
    while Instant::now() < deadline {
        session.poll();
        if session.latest().is_some_and(|doc| {
            doc.path
                .as_ref()
                .is_some_and(|path| path.ends_with("b.txt"))
                && doc.status == PreviewStatus::Ready
        }) {
            matched = true;
            break;
        }
        std::thread::sleep(Duration::from_millis(2));
    }
    assert!(matched, "latest request should publish");
    let published_version = session.latest().unwrap().path.clone();
    session.clear();
    session.poll();
    assert!(session.latest().is_none());
    assert!(!session.is_loading());
    drop(session);
    let _ = published_version;
}

#[test]
fn path_formatter_applies_workspace_home_absolute_priority_and_lexical_rules() {
    let home = Path::new("/home/alice");
    let workspace = Path::new("/home/alice/projects/lugide");
    // Workspace-relative takes priority over home-relative.
    assert_eq!(
        format_path(
            Path::new("/home/alice/projects/lugide/crates/core/src/window.rs"),
            Some(workspace),
            Some(home)
        ),
        "crates/core/src/window.rs"
    );
    // Outside workspace but inside home uses ~/.
    assert_eq!(
        format_path(
            Path::new("/home/alice/other-project/src/main.rs"),
            Some(workspace),
            Some(home)
        ),
        "~/other-project/src/main.rs"
    );
    // Outside home stays absolute.
    assert_eq!(
        format_path(
            Path::new("/opt/shared/config/app.toml"),
            Some(workspace),
            Some(home)
        ),
        "/opt/shared/config/app.toml"
    );
    // Lexical normalization collapses . / .. without touching the filesystem.
    assert_eq!(
        format_path(
            Path::new("/home/alice/projects/lugide/./crates/../crates/./lugide-core/src/lib.rs"),
            Some(workspace),
            Some(home)
        ),
        "crates/lugide-core/src/lib.rs"
    );
    // Spaces are preserved; separators are normalized.
    assert_eq!(
        format_path(
            Path::new("/home/alice/projects/lugide/my dir/file name.txt"),
            Some(workspace),
            Some(home)
        ),
        "my dir/file name.txt"
    );
    // Prefix sibling with a shared string prefix must not be stripped.
    assert_eq!(
        format_path(
            Path::new("/home/alice/projects/lugide-other/file.rs"),
            Some(workspace),
            Some(home)
        ),
        "~/projects/lugide-other/file.rs"
    );
    let _ = &home;
    assert_eq!(
        format_path(
            Path::new("/opt/elsewhere/lugide-other/file.rs"),
            Some(workspace),
            Some(home)
        ),
        "/opt/elsewhere/lugide-other/file.rs"
    );
    // Symlinks are not canonicalized: the presented path is normalized only.
    assert_eq!(
        format_path(
            Path::new("/home/alice/projects/lugide/linked-out/docs/readme.md"),
            Some(workspace),
            Some(home)
        ),
        "linked-out/docs/readme.md"
    );
    // Missing workspace root: still falls back to ~/ or absolute predictably.
    assert_eq!(
        format_path(Path::new("/home/alice/notes/todo.md"), None, Some(home)),
        "~/notes/todo.md"
    );
    assert_eq!(
        format_path(Path::new("/var/tmp/data.bin"), None, Some(home)),
        "/var/tmp/data.bin"
    );
    // A filesystem root as workspace is too broad to turn absolute paths into
    // misleading relative paths.
    assert_eq!(
        format_path(Path::new("/etc/hosts"), Some(Path::new("/")), Some(home)),
        "/etc/hosts"
    );
    // Workspace root itself and home itself format predictably.
    assert_eq!(format_path(workspace, Some(workspace), Some(home)), ".");
    assert_eq!(format_path(home, Some(workspace), Some(home)), "~");
    // PathFormatContext mirrors the same rules.
    let ctx = PathFormatContext::new(Some(workspace.to_path_buf()), Some(home.to_path_buf()));
    assert_eq!(
        ctx.format(Path::new("/home/alice/projects/lugide/src/main.rs")),
        "src/main.rs"
    );
}

#[test]
fn providers_display_formatted_path_once_and_git_files_respect_active_workspace() {
    let dir = TempDir::new("path-providers");
    dir.mkdir(".git");
    dir.write("outside.txt", "outside\n");
    dir.write("workspace/src/main.rs", "fn main() {}\n");
    dir.write("workspace/readme.md", "readme\n");

    let files = FileProvider::new(dir.path().join("workspace")).collect(&AtomicBool::new(false));
    let main_item = files
        .iter()
        .find(|item| item.title == "src/main.rs")
        .expect("workspace-relative file title");
    assert_eq!(main_item.subtitle, "file");
    assert!(
        !main_item.subtitle.contains("src/main.rs"),
        "path must not be repeated in subtitle"
    );
    assert_eq!(
        main_item.path.as_deref(),
        Some(dir.path().join("workspace/src/main.rs").as_path())
    );

    // Git provider walks the whole git root but formats display paths relative to
    // the active workspace (`start`), never exposing the git root as prefix.
    let git = GitFilesProvider::new(dir.path().join("workspace")).collect(&AtomicBool::new(false));
    let inside = git
        .iter()
        .find(|item| {
            item.path
                .as_deref()
                .is_some_and(|p| p.ends_with("workspace/src/main.rs"))
        })
        .expect("git file inside workspace");
    assert_eq!(inside.title, "src/main.rs");
    assert_eq!(inside.subtitle, "git file");
    let outside = git
        .iter()
        .find(|item| {
            item.path
                .as_deref()
                .is_some_and(|p| p.ends_with("outside.txt"))
        })
        .expect("git file outside workspace");
    assert!(
        outside.title.starts_with('/'),
        "file outside active workspace must stay absolute (or ~-relative), got {}",
        outside.title
    );
    assert!(!outside.title.contains("workspace/"));
    assert!(!outside.subtitle.contains("outside.txt"));
}

#[test]
fn grep_pattern_options_snippets_errors_limit_and_preview_focus() {
    let dir = TempDir::new("grep-advanced");
    let long_line = format!("{}needle middle needle{}", "x".repeat(180), "y".repeat(40));
    dir.write(
        "src/main.rs",
        &format!("fn main() {{\n\tlet Needle = 1;\n    let needle = 2;\n{long_line}\n}}\n"),
    );
    let provider = GrepProvider::new(dir.path());
    let cancel = AtomicBool::new(false);

    // Vim-compatible search translation: word boundaries and explicit case flags.
    let word = provider
        .search_query_result(r"\<needle\>", &cancel)
        .unwrap();
    assert_eq!(word.len(), 2);
    let explicit_insensitive = provider.search_query_result(r"\cNEEDLE", &cancel).unwrap();
    assert_eq!(explicit_insensitive.len(), 3);
    let explicit_sensitive = provider.search_query_result(r"\Cneedle", &cancel).unwrap();
    assert_eq!(explicit_sensitive.len(), 2);
    let case_sensitive = GrepProvider::new(dir.path())
        .ignorecase(false)
        .search_query_result("needle", &cancel)
        .unwrap();
    assert_eq!(case_sensitive.len(), 2);

    // Long snippets centre on the first match and retain accurate highlight offsets.
    let long_match = explicit_sensitive
        .iter()
        .find(|found| found.item.location.unwrap().line == 3)
        .expect("long line match");
    let snippet = long_match.item.snippet.as_deref().unwrap();
    assert!(snippet.contains("needle"));
    assert!(snippet.chars().count() <= 162);
    assert!(snippet.starts_with('…') || snippet.starts_with('x'));
    assert!(snippet.ends_with('…') || snippet.ends_with('y'));
    let subtitle_chars: Vec<char> = long_match.item.subtitle.chars().collect();
    let highlighted: String = long_match
        .subtitle_indices
        .iter()
        .filter_map(|index| subtitle_chars.get(*index as usize).copied())
        .collect();
    assert!(
        highlighted.contains("needle"),
        "highlighted={highlighted:?}"
    );
    // Whitespace-preserving snippet: a match on leading whitespace stays highlighted.
    let ws_provider = GrepProvider::new(dir.path());
    dir.write("ws.txt", "    needle\n");
    let ws = ws_provider.search_query("^    needle$", &cancel);
    assert_eq!(ws.len(), 1);
    assert_eq!(ws[0].item.subtitle, "1:1      needle");

    // Invalid regex returns a structured error and the session exposes it with no stale results.
    let err = provider.search_query_result("(", &cancel).unwrap_err();
    assert!(err.contains("Invalid pattern") || err.contains("E55"));
    let mut session = FinderSession::new(Box::new(GrepProvider::new(dir.path())));
    session.set_query("(");
    assert!(wait_until(&mut session, |s| {
        !s.is_loading() && s.query_error().is_some()
    }));
    assert!(session.results().is_empty());
    assert!(!session.results_are_current("("));
    session.set_query("needle");
    assert!(!session.results_are_current("needle"));
    assert!(wait_until(&mut session, |s| {
        s.results_are_current("needle") && s.results().len() == 4
    }));
    assert!(!session.results_are_current("other"));

    // Query-driven results also obey the session limit.
    let limited = FinderSession::with_limit(Box::new(GrepProvider::new(dir.path())), 1);
    let mut limited = limited;
    limited.set_query("needle");
    assert!(wait_until(&mut limited, |s| {
        s.results_are_current("needle")
    }));
    assert_eq!(limited.results().len(), 1);

    // Preview focuses a match far beyond the normal 128 KiB read budget.
    let mut big = String::new();
    for i in 0..5000 {
        if i == 4500 {
            big.push_str("target needle here\n");
        } else {
            big.push_str(&format!("filler line {i:04} ........................\n"));
        }
    }
    dir.write("big.txt", &big);
    let request = PreviewRequest::file(dir.path().join("big.txt"))
        .with_location(FinderLocation::new(4500, 7))
        .with_query(r"\Cneedle", true)
        .with_context_lines(2)
        .with_max_bytes(4096);
    let preview = load_preview(&request, &cancel);
    assert_eq!(preview.status, PreviewStatus::Ready);
    assert_eq!(preview.lines.len(), 5);
    let focus = &preview.lines[preview.focused_line.unwrap()];
    assert_eq!(focus.number, 4501);
    assert!(focus.text.contains("needle"));
    assert_eq!(focus.matches, vec![(7, 13)]);
    assert_eq!(preview.selected_match, Some((7, 13)));
}
