//! Platform-independent system clipboard abstraction for Lugide.
//!
//! Native clipboard access uses `arboard` (Wayland/X11, macOS, Windows) on a
//! dedicated worker thread so UI operations never block. OSC 52 is available as
//! a copy fallback for SSH/remote terminals and tmux passthrough; OSC 52 paste
//! is not universally queryable and returns an explicit unsupported error.

use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine as _;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, SyncSender, TryRecvError, TrySendError};
use std::sync::Arc;
use std::thread::{self, JoinHandle};
use thiserror::Error;

const QUEUE_CAPACITY: usize = 32;
const MAX_OSC52_BYTES: usize = 100_000;

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ClipboardError {
    #[error("clipboard is unavailable: {0}")]
    Unavailable(String),
    #[error("clipboard provider is not supported: {0}")]
    Unsupported(String),
    #[error("clipboard error: {0}")]
    Backend(String),
    #[error("clipboard request queue is full")]
    Busy,
    #[error("clipboard shutdown")]
    Shutdown,
}

/// Synchronous provider interface implemented by native, OSC52, mock, and
/// extension clipboard providers.
pub trait ClipboardProvider {
    fn name(&self) -> &'static str;
    fn copy(&mut self, text: &str) -> Result<(), ClipboardError>;
    fn paste(&mut self) -> Result<String, ClipboardError>;
    /// Return a terminal escape sequence that must be written by the host
    /// (for OSC 52 style providers), if any.
    fn take_osc52(&mut self) -> Option<String> {
        None
    }
}

/// Test/dependency-injection provider backed by shared in-memory storage.
#[derive(Clone, Default)]
pub struct MockClipboard {
    content: Arc<std::sync::Mutex<Option<String>>>,
    fail_copy: Arc<AtomicBool>,
    fail_paste: Arc<AtomicBool>,
}

impl MockClipboard {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn set_fail_copy(&self, fail: bool) {
        self.fail_copy.store(fail, Ordering::SeqCst);
    }

    pub fn set_fail_paste(&self, fail: bool) {
        self.fail_paste.store(fail, Ordering::SeqCst);
    }

    pub fn content(&self) -> Option<String> {
        self.content
            .lock()
            .unwrap_or_else(|err| err.into_inner())
            .clone()
    }
}

impl ClipboardProvider for MockClipboard {
    fn name(&self) -> &'static str {
        "mock"
    }

    fn copy(&mut self, text: &str) -> Result<(), ClipboardError> {
        if self.fail_copy.load(Ordering::SeqCst) {
            return Err(ClipboardError::Backend("mock copy failure".to_string()));
        }
        *self.content.lock().unwrap_or_else(|e| e.into_inner()) = Some(text.to_string());
        Ok(())
    }

    fn paste(&mut self) -> Result<String, ClipboardError> {
        if self.fail_paste.load(Ordering::SeqCst) {
            return Err(ClipboardError::Backend("mock paste failure".to_string()));
        }
        self.content
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
            .ok_or_else(|| ClipboardError::Unavailable("mock clipboard is empty".to_string()))
    }
}

/// Native system clipboard provider backed by `arboard`.
pub struct NativeClipboard {
    clipboard: Option<arboard::Clipboard>,
    unavailable_reason: Option<String>,
}

impl NativeClipboard {
    pub fn new() -> Self {
        match arboard::Clipboard::new() {
            Ok(clipboard) => Self {
                clipboard: Some(clipboard),
                unavailable_reason: None,
            },
            Err(err) => Self {
                clipboard: None,
                unavailable_reason: Some(err.to_string()),
            },
        }
    }
}

impl Default for NativeClipboard {
    fn default() -> Self {
        Self::new()
    }
}

impl ClipboardProvider for NativeClipboard {
    fn name(&self) -> &'static str {
        "native"
    }

    fn copy(&mut self, text: &str) -> Result<(), ClipboardError> {
        let Some(clipboard) = self.clipboard.as_mut() else {
            return Err(ClipboardError::Unavailable(
                self.unavailable_reason
                    .clone()
                    .unwrap_or_else(|| "no native display clipboard".to_string()),
            ));
        };
        clipboard
            .set_text(text.to_string())
            .map_err(|err| ClipboardError::Backend(err.to_string()))
    }

    fn paste(&mut self) -> Result<String, ClipboardError> {
        let Some(clipboard) = self.clipboard.as_mut() else {
            return Err(ClipboardError::Unavailable(
                self.unavailable_reason
                    .clone()
                    .unwrap_or_else(|| "no native display clipboard".to_string()),
            ));
        };
        clipboard
            .get_text()
            .map_err(|err| ClipboardError::Backend(err.to_string()))
    }
}

/// Environment relevant to clipboard provider selection.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ClipboardEnv {
    pub ssh: bool,
    pub tmux: bool,
    pub wayland: bool,
    pub x11: bool,
    pub term_program: String,
}

impl ClipboardEnv {
    pub fn from_process() -> Self {
        let has = |name: &str| std::env::var_os(name).is_some_and(|v| !v.is_empty());
        let ssh = has("SSH_CONNECTION") || has("SSH_TTY") || has("SSH_CLIENT");
        let tmux = has("TMUX");
        let wayland = has("WAYLAND_DISPLAY");
        let x11 = has("DISPLAY");
        let term_program = std::env::var("TERM_PROGRAM").unwrap_or_default();
        Self {
            ssh,
            tmux,
            wayland,
            x11,
            term_program,
        }
    }

    fn has_display(&self) -> bool {
        self.wayland || self.x11
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProviderKind {
    Native,
    Osc52,
}

/// Choose clipboard providers in fallback order using environment hints.
pub fn select_providers(env: &ClipboardEnv) -> Vec<ProviderKind> {
    if env.ssh || !env.has_display() {
        vec![ProviderKind::Osc52]
    } else if env.tmux {
        vec![ProviderKind::Osc52, ProviderKind::Native]
    } else {
        vec![ProviderKind::Native, ProviderKind::Osc52]
    }
}

/// Build an OSC 52 clipboard escape sequence for UTF-8 text.
/// `tmux_wrap` wraps the sequence in tmux DCS passthrough with doubled ESCs.
pub fn osc52_sequence(text: &str, tmux_wrap: bool) -> Result<String, ClipboardError> {
    if text.len() > MAX_OSC52_BYTES {
        return Err(ClipboardError::Unsupported(format!(
            "text is too large for OSC 52 ({} bytes > {MAX_OSC52_BYTES})",
            text.len()
        )));
    }
    let encoded = BASE64.encode(text.as_bytes());
    let inner = format!("\x1b]52;c;{encoded}\x07");
    if tmux_wrap {
        Ok(format!("\x1bPtmux;\x1b\x1b]52;c;{encoded}\x07\x1b\\"))
    } else {
        Ok(inner)
    }
}

/// OSC 52 copy fallback provider. Copy produces a pending escape sequence that
/// the host writes to its terminal; paste is explicitly unsupported.
pub struct Osc52Clipboard {
    tmux_wrap: bool,
    pending: Vec<String>,
}

impl Osc52Clipboard {
    pub fn new(tmux_wrap: bool) -> Self {
        Self {
            tmux_wrap,
            pending: Vec::new(),
        }
    }

    pub fn take_pending(&mut self) -> Vec<String> {
        std::mem::take(&mut self.pending)
    }
}

impl ClipboardProvider for Osc52Clipboard {
    fn name(&self) -> &'static str {
        "osc52"
    }

    fn copy(&mut self, text: &str) -> Result<(), ClipboardError> {
        let sequence = osc52_sequence(text, self.tmux_wrap)?;
        self.pending.push(sequence);
        Ok(())
    }

    fn paste(&mut self) -> Result<String, ClipboardError> {
        Err(ClipboardError::Unsupported(
            "OSC 52 paste is not reliably supported; use a native clipboard provider or terminal paste"
                .to_string(),
        ))
    }

    fn take_osc52(&mut self) -> Option<String> {
        if self.pending.is_empty() {
            None
        } else {
            Some(self.pending.remove(0))
        }
    }
}

/// Chain of providers used inside the worker thread.
struct ProviderChain {
    providers: Vec<Box<dyn ClipboardProvider>>,
}

impl ProviderChain {
    fn detect(env: &ClipboardEnv) -> Self {
        let mut providers: Vec<Box<dyn ClipboardProvider>> = Vec::new();
        for kind in select_providers(env) {
            match kind {
                ProviderKind::Native => providers.push(Box::new(NativeClipboard::new())),
                ProviderKind::Osc52 => {
                    providers.push(Box::new(Osc52Clipboard::new(env.tmux)));
                }
            }
        }
        Self { providers }
    }

    fn active_name(&self) -> String {
        self.providers
            .iter()
            .map(|provider| provider.name())
            .collect::<Vec<_>>()
            .join("+")
    }

    fn copy(&mut self, text: &str) -> Result<Option<String>, ClipboardError> {
        if self.providers.is_empty() {
            return Err(ClipboardError::Unavailable(
                "no clipboard provider is available".to_string(),
            ));
        }
        let mut last_error = None;
        for provider in &mut self.providers {
            match provider.copy(text) {
                Ok(()) => return Ok(provider.take_osc52()),
                Err(err) => last_error = Some(err),
            }
        }
        Err(last_error.unwrap_or(ClipboardError::Unavailable(
            "clipboard copy unavailable".to_string(),
        )))
    }

    fn paste(&mut self) -> Result<String, ClipboardError> {
        let mut last_error = None;
        for provider in &mut self.providers {
            match provider.paste() {
                Ok(text) => return Ok(text),
                Err(err) => last_error = Some(err),
            }
        }
        Err(last_error.unwrap_or(ClipboardError::Unavailable(
            "clipboard paste unavailable".to_string(),
        )))
    }
}

#[derive(Debug)]
pub enum ClipboardEvent {
    CopyFinished {
        id: u64,
        provider: String,
        result: Result<(), ClipboardError>,
    },
    PasteFinished {
        id: u64,
        provider: String,
        result: Result<String, ClipboardError>,
    },
    Osc52 {
        id: u64,
        sequence: String,
    },
}

enum Command {
    Copy { id: u64, text: String },
    Paste { id: u64 },
    Shutdown,
}

/// Nonblocking clipboard manager with a bounded request queue and dedicated
/// worker thread. UI code enqueues copy/paste requests and polls events.
pub struct ClipboardManager {
    tx: SyncSender<Command>,
    rx: Receiver<ClipboardEvent>,
    next_id: u64,
    provider_summary: String,
    worker: Option<JoinHandle<()>>,
}

impl ClipboardManager {
    /// Detect clipboard providers from the current process environment.
    pub fn detect() -> Self {
        let env = ClipboardEnv::from_process();
        let summary = select_providers(&env)
            .into_iter()
            .map(|kind| match kind {
                ProviderKind::Native => "native",
                ProviderKind::Osc52 => "osc52",
            })
            .collect::<Vec<_>>()
            .join("+");
        Self::spawn(summary, move || ProviderChain::detect(&env))
    }

    /// Construct a manager with mock providers (used by tests).
    pub fn with_mock(mock: MockClipboard) -> Self {
        Self::spawn("mock".to_string(), move || ProviderChain {
            providers: vec![Box::new(mock)],
        })
    }

    fn spawn<F>(provider_summary: String, factory: F) -> Self
    where
        F: FnOnce() -> ProviderChain + Send + 'static,
    {
        let (tx, rx_cmd) = mpsc::sync_channel::<Command>(QUEUE_CAPACITY);
        let (tx_ev, rx) = mpsc::channel::<ClipboardEvent>();
        let worker = thread::Builder::new()
            .name("lugide-clipboard".to_string())
            .spawn(move || {
                let mut chain = factory();
                let name = chain.active_name();
                while let Ok(command) = rx_cmd.recv() {
                    match command {
                        Command::Copy { id, text } => {
                            let result = chain.copy(&text);
                            match result {
                                Ok(sequence) => {
                                    if let Some(sequence) = sequence {
                                        let _ = tx_ev.send(ClipboardEvent::Osc52 { id, sequence });
                                    }
                                    let _ = tx_ev.send(ClipboardEvent::CopyFinished {
                                        id,
                                        provider: name.clone(),
                                        result: Ok(()),
                                    });
                                }
                                Err(err) => {
                                    let _ = tx_ev.send(ClipboardEvent::CopyFinished {
                                        id,
                                        provider: name.clone(),
                                        result: Err(err),
                                    });
                                }
                            }
                        }
                        Command::Paste { id } => {
                            let result = chain.paste();
                            let _ = tx_ev.send(ClipboardEvent::PasteFinished {
                                id,
                                provider: name.clone(),
                                result,
                            });
                        }
                        Command::Shutdown => break,
                    }
                }
            })
            .ok();
        Self {
            tx,
            rx,
            next_id: 1,
            provider_summary,
            worker,
        }
    }

    pub fn provider_summary(&self) -> &str {
        &self.provider_summary
    }

    pub fn copy_async(&mut self, text: String) -> Result<u64, ClipboardError> {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        match self.tx.try_send(Command::Copy { id, text }) {
            Ok(()) => Ok(id),
            Err(TrySendError::Full(_)) => Err(ClipboardError::Busy),
            Err(TrySendError::Disconnected(_)) => Err(ClipboardError::Shutdown),
        }
    }

    pub fn paste_async(&mut self) -> Result<u64, ClipboardError> {
        let id = self.next_id;
        self.next_id = self.next_id.wrapping_add(1);
        match self.tx.try_send(Command::Paste { id }) {
            Ok(()) => Ok(id),
            Err(TrySendError::Full(_)) => Err(ClipboardError::Busy),
            Err(TrySendError::Disconnected(_)) => Err(ClipboardError::Shutdown),
        }
    }

    pub fn poll(&mut self) -> Vec<ClipboardEvent> {
        let mut events = Vec::new();
        loop {
            match self.rx.try_recv() {
                Ok(event) => events.push(event),
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => break,
            }
        }
        events
    }

    pub fn shutdown(&mut self) {
        let _ = self.tx.try_send(Command::Shutdown);
        if let Some(worker) = self.worker.take() {
            let _ = worker.join();
        }
    }
}

impl Drop for ClipboardManager {
    fn drop(&mut self) {
        self.shutdown();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mock_copy_and_paste_round_trip_nonblocking() {
        let mock = MockClipboard::new();
        let mut manager = ClipboardManager::with_mock(mock.clone());
        let copy_id = manager.copy_async("hello\nworld".to_string()).unwrap();
        let paste_id = manager.paste_async().unwrap();
        assert_ne!(copy_id, paste_id);
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let mut copied = false;
        let mut pasted = None;
        while std::time::Instant::now() < deadline && (!copied || pasted.is_none()) {
            for event in manager.poll() {
                match event {
                    ClipboardEvent::CopyFinished { id, result, .. } => {
                        assert_eq!(id, copy_id);
                        result.unwrap();
                        copied = true;
                    }
                    ClipboardEvent::PasteFinished { id, result, .. } => {
                        assert_eq!(id, paste_id);
                        pasted = Some(result.unwrap());
                    }
                    ClipboardEvent::Osc52 { .. } => {}
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert!(copied);
        assert_eq!(pasted.as_deref(), Some("hello\nworld"));
        assert_eq!(mock.content().as_deref(), Some("hello\nworld"));
    }

    #[test]
    fn provider_errors_are_reported_without_panicking() {
        let mock = MockClipboard::new();
        mock.set_fail_copy(true);
        mock.set_fail_paste(true);
        let mut manager = ClipboardManager::with_mock(mock);
        manager.copy_async("x".to_string()).unwrap();
        manager.paste_async().unwrap();
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(2);
        let mut failures = 0;
        while std::time::Instant::now() < deadline && failures < 2 {
            for event in manager.poll() {
                match event {
                    ClipboardEvent::CopyFinished { result, .. } => {
                        if result.is_err() {
                            failures += 1;
                        }
                    }
                    ClipboardEvent::PasteFinished { result, .. } => {
                        if result.is_err() {
                            failures += 1;
                        }
                    }
                    ClipboardEvent::Osc52 { .. } => {}
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(failures, 2);
    }

    #[test]
    fn environment_selection_prefers_osc52_for_ssh_and_headless() {
        let ssh = ClipboardEnv {
            ssh: true,
            tmux: true,
            wayland: true,
            ..Default::default()
        };
        assert_eq!(select_providers(&ssh), vec![ProviderKind::Osc52]);
        let headless = ClipboardEnv::default();
        assert_eq!(select_providers(&headless), vec![ProviderKind::Osc52]);
        let desktop = ClipboardEnv {
            x11: true,
            ..Default::default()
        };
        assert_eq!(
            select_providers(&desktop),
            vec![ProviderKind::Native, ProviderKind::Osc52]
        );
        let tmux_desktop = ClipboardEnv {
            wayland: true,
            tmux: true,
            ..Default::default()
        };
        assert_eq!(
            select_providers(&tmux_desktop),
            vec![ProviderKind::Osc52, ProviderKind::Native]
        );
    }

    #[test]
    fn osc52_sequences_and_tmux_wrapping_are_utf8_safe() {
        let plain = osc52_sequence("héllo", false).unwrap();
        assert!(plain.starts_with("\x1b]52;c;"));
        assert!(plain.ends_with('\x07'));
        let payload = BASE64.encode("héllo".as_bytes());
        assert!(plain.contains(&payload));
        let wrapped = osc52_sequence("hello", true).unwrap();
        assert!(wrapped.starts_with("\x1bPtmux;\x1b\x1b]52;c;"));
        assert!(wrapped.contains(&BASE64.encode("hello".as_bytes())));
        assert!(wrapped.ends_with("\x07\x1b\\"));
    }

    #[test]
    fn osc52_size_cap_and_paste_unsupported() {
        let huge = "x".repeat(MAX_OSC52_BYTES + 1);
        assert!(matches!(
            osc52_sequence(&huge, false),
            Err(ClipboardError::Unsupported(_))
        ));
        let mut provider = Osc52Clipboard::new(false);
        provider.copy("ok").unwrap();
        assert_eq!(provider.take_pending().len(), 1);
        assert!(matches!(
            provider.paste(),
            Err(ClipboardError::Unsupported(_))
        ));
    }

    #[test]
    fn bounded_queue_reports_busy_and_shutdown_is_clean() {
        let (tx, rx) = mpsc::sync_channel::<Command>(1);
        tx.try_send(Command::Shutdown).unwrap();
        assert!(matches!(
            tx.try_send(Command::Shutdown),
            Err(TrySendError::Full(_))
        ));
        drop(rx);
        let mut manager = ClipboardManager::with_mock(MockClipboard::new());
        manager.shutdown();
        assert!(matches!(
            manager.copy_async("x".to_string()),
            Err(ClipboardError::Shutdown)
        ));
    }
}
