use std::io::Read;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::thread::{self, JoinHandle};

use lugide_search::{SearchOptions, SearchPattern};
use lugide_syntax::{DocumentSyntax, HighlightGroup, LanguageId};
use regex::RegexBuilder;

use crate::types::FinderLocation;

/// Default preview byte budget (bounded so selection changes stay responsive).
pub const DEFAULT_PREVIEW_MAX_BYTES: usize = 128 * 1024;
/// Default maximum lines displayed in the preview pane.
pub const DEFAULT_PREVIEW_MAX_LINES: usize = 400;
/// Default surrounding context lines for grep previews.
pub const DEFAULT_PREVIEW_CONTEXT_LINES: usize = 6;
/// Syntax parsing is skipped above this size for preview snapshots.
pub const PREVIEW_SYNTAX_MAX_BYTES: usize = 512 * 1024;
/// Files larger than the normal byte budget may still be scanned up to this
/// bound when a concrete match location must be focused.
pub const PREVIEW_LOCATION_MAX_BYTES: usize = 2 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewRequest {
    /// File path to read when `buffer_text` is not supplied.
    pub path: Option<PathBuf>,
    /// Path used for language detection (defaults to `path`).
    pub language_path: Option<PathBuf>,
    /// Owned snapshot of an open/unsaved buffer. Takes precedence over `path`.
    pub buffer_text: Option<String>,
    /// Selected match/line target (zero-based).
    pub location: Option<FinderLocation>,
    /// Query used for highlighting matches in the preview.
    pub query: Option<String>,
    /// True for regex live-grep queries, false for literal fuzzy-finder text.
    pub query_is_regex: bool,
    /// Case behavior used for regex queries (mirrors editor search options).
    pub search_options: SearchOptions,
    /// Lines of context around `location` (grep previews).
    pub context_lines: usize,
    pub max_bytes: usize,
    pub max_lines: usize,
}

impl PreviewRequest {
    pub fn file(path: impl Into<PathBuf>) -> Self {
        let path = path.into();
        Self {
            language_path: Some(path.clone()),
            path: Some(path),
            buffer_text: None,
            location: None,
            query: None,
            query_is_regex: false,
            search_options: SearchOptions {
                ignorecase: true,
                smartcase: true,
                wrapscan: false,
            },
            context_lines: DEFAULT_PREVIEW_CONTEXT_LINES,
            max_bytes: DEFAULT_PREVIEW_MAX_BYTES,
            max_lines: DEFAULT_PREVIEW_MAX_LINES,
        }
    }

    pub fn buffer(text: impl Into<String>, path: Option<PathBuf>) -> Self {
        Self {
            language_path: path.clone(),
            path,
            buffer_text: Some(text.into()),
            location: None,
            query: None,
            query_is_regex: false,
            search_options: SearchOptions {
                ignorecase: true,
                smartcase: true,
                wrapscan: false,
            },
            context_lines: DEFAULT_PREVIEW_CONTEXT_LINES,
            max_bytes: DEFAULT_PREVIEW_MAX_BYTES,
            max_lines: DEFAULT_PREVIEW_MAX_LINES,
        }
    }

    pub fn with_location(mut self, location: FinderLocation) -> Self {
        self.location = Some(location);
        self
    }

    pub fn with_query(mut self, query: impl Into<String>, is_regex: bool) -> Self {
        self.query = Some(query.into());
        self.query_is_regex = is_regex;
        self
    }

    pub fn with_search_options(mut self, search_options: SearchOptions) -> Self {
        self.search_options = search_options;
        self
    }

    pub fn with_context_lines(mut self, lines: usize) -> Self {
        self.context_lines = lines;
        self
    }

    pub fn with_max_lines(mut self, lines: usize) -> Self {
        self.max_lines = lines;
        self
    }

    pub fn with_max_bytes(mut self, bytes: usize) -> Self {
        self.max_bytes = bytes;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum PreviewStatus {
    Ready,
    Empty,
    Missing,
    Binary,
    Unreadable(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PreviewHighlight {
    /// Character range within the line (start inclusive, end exclusive).
    pub start: usize,
    pub end: usize,
    pub group: HighlightGroup,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewLine {
    /// One-based original line number.
    pub number: usize,
    pub text: String,
    pub syntax: Vec<PreviewHighlight>,
    /// All query matches on this line as character ranges.
    pub matches: Vec<(usize, usize)>,
    pub is_focus: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PreviewDocument {
    pub status: PreviewStatus,
    pub path: Option<PathBuf>,
    pub lines: Vec<PreviewLine>,
    /// One-based line number of the first displayed line.
    pub first_line: usize,
    pub total_lines: usize,
    /// Index into `lines` for the focused selected line, if any.
    pub focused_line: Option<usize>,
    /// Character range of the selected occurrence on the focused line.
    pub selected_match: Option<(usize, usize)>,
    pub truncated: bool,
    pub error: Option<String>,
}

impl PreviewDocument {
    fn status_only(status: PreviewStatus, path: Option<PathBuf>, error: Option<String>) -> Self {
        Self {
            status,
            path,
            lines: Vec::new(),
            first_line: 1,
            total_lines: 0,
            focused_line: None,
            selected_match: None,
            truncated: false,
            error,
        }
    }
}

fn floor_boundary(text: &str, mut byte: usize) -> usize {
    byte = byte.min(text.len());
    while byte > 0 && !text.is_char_boundary(byte) {
        byte -= 1;
    }
    byte
}

fn byte_to_char(text: &str, byte: usize) -> usize {
    let safe = floor_boundary(text, byte);
    text[..safe].chars().count()
}

fn compile_literal_highlight_regex(query: &str) -> Option<regex::Regex> {
    if query.is_empty() {
        return None;
    }
    let escaped = regex::escape(query);
    let has_uppercase = query.chars().any(char::is_uppercase);
    RegexBuilder::new(&escaped)
        .case_insensitive(!has_uppercase)
        .build()
        .ok()
}

fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n")
}

fn truncated_at_char_boundary(text: &str, max_bytes: usize) -> (&str, bool) {
    if text.len() <= max_bytes {
        return (text, false);
    }
    let mut end = max_bytes;
    while end > 0 && !text.is_char_boundary(end) {
        end -= 1;
    }
    (&text[..end], true)
}

/// Load a bounded preview synchronously. Called on the preview worker in the
/// app; exposed for tests and deterministic rendering checks.
pub fn load_preview(request: &PreviewRequest, cancel: &AtomicBool) -> PreviewDocument {
    if cancel.load(Ordering::Relaxed) {
        return PreviewDocument::status_only(
            PreviewStatus::Unreadable("cancelled".to_string()),
            request.path.clone(),
            Some("cancelled".to_string()),
        );
    }
    let (raw, input_truncated) = if let Some(buffer) = &request.buffer_text {
        let (text, truncated) = truncated_at_char_boundary(buffer, request.max_bytes.max(1));
        (text.to_string(), truncated)
    } else if let Some(path) = &request.path {
        if path.is_dir() {
            return PreviewDocument::status_only(
                PreviewStatus::Unreadable("directory".to_string()),
                Some(path.clone()),
                Some("directory".to_string()),
            );
        }
        let metadata = match std::fs::metadata(path) {
            Ok(metadata) => metadata,
            Err(err) if err.kind() == std::io::ErrorKind::NotFound => {
                return PreviewDocument::status_only(
                    PreviewStatus::Missing,
                    Some(path.clone()),
                    Some("file not found".to_string()),
                );
            }
            Err(err) => {
                return PreviewDocument::status_only(
                    PreviewStatus::Unreadable(err.to_string()),
                    Some(path.clone()),
                    Some(err.to_string()),
                );
            }
        };
        if !metadata.is_file() {
            return PreviewDocument::status_only(
                PreviewStatus::Unreadable("not a regular file".to_string()),
                Some(path.clone()),
                Some("not a regular file".to_string()),
            );
        }
        let Ok(file) = std::fs::File::open(path) else {
            return PreviewDocument::status_only(
                PreviewStatus::Unreadable("cannot open file".to_string()),
                Some(path.clone()),
                Some("cannot open file".to_string()),
            );
        };
        let mut bytes = Vec::new();
        let read_limit = if request.location.is_some() {
            request.max_bytes.max(PREVIEW_LOCATION_MAX_BYTES)
        } else {
            request.max_bytes.max(1)
        };
        let limit = read_limit as u64;
        let mut handle = file.take(limit.saturating_add(1));
        if let Err(err) = handle.read_to_end(&mut bytes) {
            return PreviewDocument::status_only(
                PreviewStatus::Unreadable(err.to_string()),
                Some(path.clone()),
                Some(err.to_string()),
            );
        }
        let truncated = bytes.len() as u64 > limit;
        if truncated {
            bytes.truncate(read_limit);
        }
        if bytes.iter().take(8192).any(|byte| *byte == 0) {
            return PreviewDocument::status_only(
                PreviewStatus::Binary,
                Some(path.clone()),
                Some("binary file".to_string()),
            );
        }
        // Trim any split UTF-8 tail introduced by byte capping.
        let text = match String::from_utf8(bytes) {
            Ok(text) => text,
            Err(err) => {
                let valid_up_to = err.utf8_error().valid_up_to();
                let mut bytes = err.into_bytes();
                bytes.truncate(valid_up_to);
                match String::from_utf8(bytes) {
                    Ok(text) => text,
                    Err(_) => {
                        return PreviewDocument::status_only(
                            PreviewStatus::Binary,
                            Some(path.clone()),
                            Some("invalid UTF-8".to_string()),
                        );
                    }
                }
            }
        };
        (text, truncated)
    } else {
        return PreviewDocument::status_only(
            PreviewStatus::Missing,
            None,
            Some("no preview source".to_string()),
        );
    };

    if cancel.load(Ordering::Relaxed) {
        return PreviewDocument::status_only(
            PreviewStatus::Unreadable("cancelled".to_string()),
            request.path.clone(),
            Some("cancelled".to_string()),
        );
    }
    if raw.as_bytes().iter().take(8192).any(|byte| *byte == 0) {
        return PreviewDocument::status_only(
            PreviewStatus::Binary,
            request.path.clone(),
            Some("binary file".to_string()),
        );
    }
    let content = normalize_newlines(&raw);
    let all_lines: Vec<&str> = content.split('\n').collect();
    let total_lines = all_lines.len();
    if total_lines == 0 || (total_lines == 1 && all_lines[0].is_empty()) {
        return PreviewDocument::status_only(PreviewStatus::Empty, request.path.clone(), None);
    }

    let max_lines = request.max_lines.max(1);
    let focus_abs = request
        .location
        .map(|location| location.line.min(total_lines.saturating_sub(1)));
    let (start, end) = if let Some(focus) = focus_abs {
        let context = request
            .context_lines
            .min(max_lines.saturating_sub(1).max(1));
        let mut start = focus.saturating_sub(context);
        let mut end = focus
            .saturating_add(context)
            .saturating_add(1)
            .min(total_lines);
        if end.saturating_sub(start) > max_lines {
            start = focus.saturating_sub(max_lines / 2);
            end = start.saturating_add(max_lines).min(total_lines);
            start = end.saturating_sub(max_lines).min(focus);
        }
        (start, end)
    } else {
        (0, total_lines.min(max_lines))
    };

    let mut line_offsets = Vec::with_capacity(total_lines);
    let mut offset = 0usize;
    for line in &all_lines {
        line_offsets.push(offset);
        offset = offset.saturating_add(line.len()).saturating_add(1);
    }

    let language = LanguageId::detect(
        request.language_path.as_deref().or(request.path.as_deref()),
        &content,
    );
    let syntax_doc = if language != LanguageId::Plain
        && content.len() <= PREVIEW_SYNTAX_MAX_BYTES
        && !cancel.load(Ordering::Relaxed)
    {
        let mut document = DocumentSyntax::new(language);
        document.parse(&content);
        Some(document)
    } else {
        None
    };

    let regex_pattern = request
        .query
        .as_deref()
        .filter(|query| request.query_is_regex && !query.is_empty())
        .and_then(|query| SearchPattern::compile(query, &request.search_options).ok());
    let literal_regex = request
        .query
        .as_deref()
        .filter(|_| !request.query_is_regex)
        .and_then(compile_literal_highlight_regex);
    let mut lines = Vec::with_capacity(end.saturating_sub(start));
    for (index, raw_line) in all_lines[start..end].iter().enumerate() {
        if cancel.load(Ordering::Relaxed) {
            return PreviewDocument::status_only(
                PreviewStatus::Unreadable("cancelled".to_string()),
                request.path.clone(),
                Some("cancelled".to_string()),
            );
        }
        let absolute_line = start + index;
        let line_text = (*raw_line).to_string();
        let mut syntax = Vec::new();
        if let Some(document) = &syntax_doc {
            let line_start = line_offsets[absolute_line];
            let line_end = line_start.saturating_add(line_text.len());
            for span in document.highlights_in_byte_range(line_start, line_end) {
                let clipped_start = span.start_byte.max(line_start);
                let clipped_end = span.end_byte.min(line_end);
                if clipped_start >= clipped_end {
                    continue;
                }
                let char_start = byte_to_char(&line_text, clipped_start - line_start);
                let char_end = byte_to_char(&line_text, clipped_end - line_start);
                if char_start < char_end {
                    syntax.push(PreviewHighlight {
                        start: char_start,
                        end: char_end,
                        group: span.group,
                    });
                }
            }
        }
        let matches: Vec<(usize, usize)> = if let Some(pattern) = &regex_pattern {
            pattern
                .find_all_in_line(&line_text)
                .into_iter()
                .filter(|(start, end)| start < end)
                .collect()
        } else if let Some(regex) = &literal_regex {
            regex
                .find_iter(&line_text)
                .map(|found| {
                    (
                        byte_to_char(&line_text, found.start()),
                        byte_to_char(&line_text, found.end()),
                    )
                })
                .filter(|(start, end)| start < end)
                .collect()
        } else {
            Vec::new()
        };
        let is_focus = focus_abs == Some(absolute_line);
        lines.push(PreviewLine {
            number: absolute_line + 1,
            text: line_text,
            syntax,
            matches,
            is_focus,
        });
    }

    let focused_line = focus_abs
        .filter(|focus| *focus >= start && *focus < end)
        .map(|focus| focus - start);
    let selected_match = match (focused_line, request.location) {
        (Some(index), Some(location)) => {
            let line = &lines[index];
            line.matches
                .iter()
                .copied()
                .find(|(start, end)| location.column >= *start && location.column < *end)
                .or_else(|| {
                    line.matches
                        .iter()
                        .copied()
                        .min_by_key(|(start, _)| start.abs_diff(location.column))
                })
        }
        _ => None,
    };

    PreviewDocument {
        status: PreviewStatus::Ready,
        path: request.path.clone(),
        lines,
        first_line: start + 1,
        total_lines,
        focused_line,
        selected_match,
        truncated: input_truncated || start > 0 || end < total_lines,
        error: None,
    }
}

struct PreviewShared {
    latest_id: u64,
    pending: Option<(u64, PreviewRequest, Arc<AtomicBool>)>,
    result: Option<(u64, PreviewDocument)>,
    version: u64,
    loading: bool,
    shutdown: bool,
}

/// Latest-wins asynchronous preview session. Calls to `request` cancel any
/// in-flight load immediately; stale responses are discarded by request id.
pub struct PreviewSession {
    shared: Arc<(Mutex<PreviewShared>, Condvar)>,
    worker: Option<JoinHandle<()>>,
    latest: Option<PreviewDocument>,
    seen_version: u64,
    next_id: u64,
    current_cancel: Option<Arc<AtomicBool>>,
}

impl PreviewSession {
    pub fn new() -> Self {
        let shared = Arc::new((
            Mutex::new(PreviewShared {
                latest_id: 0,
                pending: None,
                result: None,
                version: 0,
                loading: false,
                shutdown: false,
            }),
            Condvar::new(),
        ));
        let worker_shared = Arc::clone(&shared);
        let worker = thread::Builder::new()
            .name("lugide-finder-preview".to_string())
            .spawn(move || preview_worker(worker_shared))
            .expect("spawn preview worker thread");
        Self {
            shared,
            worker: Some(worker),
            latest: None,
            seen_version: 0,
            next_id: 1,
            current_cancel: None,
        }
    }

    /// Queue a preview request, cancelling any in-flight work. Returns the
    /// request id used for stale-result rejection.
    pub fn request(&mut self, request: PreviewRequest) -> u64 {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        if let Some(previous) = self.current_cancel.take() {
            previous.store(true, Ordering::SeqCst);
        }
        let cancel = Arc::new(AtomicBool::new(false));
        self.current_cancel = Some(Arc::clone(&cancel));
        let (lock, condition) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|err| err.into_inner());
        state.latest_id = id;
        state.pending = Some((id, request, cancel));
        state.loading = true;
        condition.notify_all();
        id
    }

    /// Drop the current preview (for example when the selected item has no
    /// previewable content).
    pub fn clear(&mut self) {
        if let Some(previous) = self.current_cancel.take() {
            previous.store(true, Ordering::SeqCst);
        }
        let (lock, _) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|err| err.into_inner());
        state.latest_id = state.latest_id.wrapping_add(1);
        state.pending = None;
        state.result = None;
        state.loading = false;
        state.version = state.version.wrapping_add(1);
        self.latest = None;
    }

    /// Poll for a newly published preview. Returns true when `latest` changed.
    pub fn poll(&mut self) -> bool {
        let (lock, _) = &*self.shared;
        let state = lock.lock().unwrap_or_else(|err| err.into_inner());
        if state.version != self.seen_version {
            self.seen_version = state.version;
            self.latest = state.result.as_ref().map(|(_, doc)| doc.clone());
            true
        } else {
            false
        }
    }

    pub fn latest(&self) -> Option<&PreviewDocument> {
        self.latest.as_ref()
    }

    pub fn is_loading(&self) -> bool {
        let (lock, _) = &*self.shared;
        let state = lock.lock().unwrap_or_else(|err| err.into_inner());
        state.loading
    }
}

impl Default for PreviewSession {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for PreviewSession {
    fn drop(&mut self) {
        if let Some(previous) = self.current_cancel.take() {
            previous.store(true, Ordering::SeqCst);
        }
        let (lock, condition) = &*self.shared;
        let mut state = lock.lock().unwrap_or_else(|err| err.into_inner());
        state.shutdown = true;
        state.loading = false;
        if let Some((_, _, cancel)) = state.pending.take() {
            cancel.store(true, Ordering::SeqCst);
        }
        condition.notify_all();
        drop(state);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

fn preview_worker(shared: Arc<(Mutex<PreviewShared>, Condvar)>) {
    loop {
        let job = {
            let (lock, condition) = &*shared;
            let mut state = lock.lock().unwrap_or_else(|err| err.into_inner());
            loop {
                if state.shutdown {
                    return;
                }
                if let Some(job) = state.pending.take() {
                    break job;
                }
                state = condition.wait(state).unwrap_or_else(|err| err.into_inner());
            }
        };
        let (id, request, cancel) = job;
        // Preview loading only publishes if it is still the newest request.
        let document = load_preview(&request, &cancel);
        if cancel.load(Ordering::SeqCst) {
            continue;
        }
        let (lock, _) = &*shared;
        let mut state = lock.lock().unwrap_or_else(|err| err.into_inner());
        if state.shutdown || state.latest_id != id || state.pending.is_some() {
            continue;
        }
        state.result = Some((id, document));
        state.version = state.version.wrapping_add(1);
        state.loading = false;
    }
}
