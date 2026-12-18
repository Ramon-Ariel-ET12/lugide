//! Floating terminal instances and toggle lifecycle.
//!
//! The manager is intentionally keyed by instance id so future Rust
//! configuration can register additional instances (`<leader>t1`, `t2`, ...)
//! while the default instance remains the only built-in one.

use crate::editor::Pending;
use crate::{
    Buffer, BufferId, Editor, EditorAction, EditorEvent, MessageLevel, Mode, TerminalId, WindowId,
};
use std::collections::BTreeMap;

pub const DEFAULT_FLOATING_TERMINAL_INSTANCE: TerminalId = 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FloatingTerminalView {
    pub instance: TerminalId,
    pub terminal_id: TerminalId,
    pub buffer_id: BufferId,
    pub name: String,
    pub command: Option<String>,
    pub visible: bool,
    pub exited: bool,
}

#[derive(Clone, Debug)]
pub struct FloatingTerminalInstance {
    pub instance: TerminalId,
    pub terminal_id: TerminalId,
    pub buffer_id: BufferId,
    pub command: Option<String>,
    pub visible: bool,
    pub exited: bool,
    /// Editor window focused when the terminal was opened (restored on
    /// hide/exit/close).
    pub previous_window: Option<WindowId>,
    /// Editor buffer focused when the terminal was opened.
    pub previous_buffer: Option<BufferId>,
}

#[derive(Clone, Debug, Default)]
pub struct FloatingTerminalManager {
    instances: BTreeMap<TerminalId, FloatingTerminalInstance>,
    active: Option<TerminalId>,
}

impl FloatingTerminalManager {
    pub fn get(&self, instance: TerminalId) -> Option<&FloatingTerminalInstance> {
        self.instances.get(&instance)
    }

    pub fn get_mut(&mut self, instance: TerminalId) -> Option<&mut FloatingTerminalInstance> {
        self.instances.get_mut(&instance)
    }

    pub fn active_visible(&self) -> Option<&FloatingTerminalInstance> {
        let active = self.active?;
        self.instances
            .get(&active)
            .filter(|inst| inst.visible && !inst.exited)
    }

    pub fn visible(&self) -> Option<&FloatingTerminalInstance> {
        self.active_visible().or_else(|| {
            self.instances
                .values()
                .find(|inst| inst.visible && !inst.exited)
        })
    }

    pub fn find_by_terminal_id(
        &self,
        terminal_id: TerminalId,
    ) -> Option<&FloatingTerminalInstance> {
        self.instances
            .values()
            .find(|inst| inst.terminal_id == terminal_id)
    }

    pub fn find_by_terminal_id_mut(
        &mut self,
        terminal_id: TerminalId,
    ) -> Option<&mut FloatingTerminalInstance> {
        self.instances
            .values_mut()
            .find(|inst| inst.terminal_id == terminal_id)
    }

    pub fn all(&self) -> impl Iterator<Item = &FloatingTerminalInstance> {
        self.instances.values()
    }

    pub fn remove(&mut self, instance: TerminalId) {
        self.instances.remove(&instance);
        if self.active == Some(instance) {
            self.active = None;
        }
    }
}

impl FloatingTerminalInstance {
    pub fn view(&self) -> FloatingTerminalView {
        FloatingTerminalView {
            instance: self.instance,
            terminal_id: self.terminal_id,
            buffer_id: self.buffer_id,
            name: self.command.clone().unwrap_or_else(|| "$SHELL".to_string()),
            command: self.command.clone(),
            visible: self.visible,
            exited: self.exited,
        }
    }
}

impl Editor {
    fn capture_focus_snapshot(&self) -> (Option<WindowId>, Option<BufferId>) {
        let window = self.window(self.active_window);
        let buffer = window.map(|w| w.buffer);
        (Some(self.active_window), buffer)
    }

    /// Restore editor focus to the window/buffer that was active before the
    /// floating terminal was opened. Falls back to a valid non-floating window
    /// if the saved target disappeared while the terminal was active.
    pub(crate) fn restore_focus_snapshot(
        &mut self,
        previous_window: Option<WindowId>,
        previous_buffer: Option<BufferId>,
    ) {
        let target_window = previous_window.filter(|id| self.window(*id).is_some());
        if let Some(id) = target_window {
            self.active_window = id;
        } else if let Some(buffer_id) = previous_buffer {
            if let Some(window) = self
                .windows
                .iter()
                .find(|w| w.buffer == buffer_id)
                .map(|w| w.id)
            {
                self.active_window = window;
            } else if self.window(self.active_window).is_none() {
                if let Some(first) = self.windows.first() {
                    self.active_window = first.id;
                }
            }
        } else if self.window(self.active_window).is_none() {
            if let Some(first) = self.windows.first() {
                self.active_window = first.id;
            }
        }
        self.ensure_cursor_visible(self.active_window);
    }

    /// If a normal window was showing the floating terminal buffer, detach it
    /// to a valid fallback buffer before the terminal buffer is removed.
    pub(crate) fn detach_removed_buffer(&mut self, removed: BufferId, fallback: Option<BufferId>) {
        let fallback = fallback
            .filter(|id| *id != removed && self.buffer(*id).is_some())
            .or_else(|| {
                self.buffers
                    .iter()
                    .find(|buffer| buffer.id() != removed && buffer.terminal_id().is_none())
                    .map(Buffer::id)
            })
            .or_else(|| {
                self.buffers
                    .iter()
                    .find(|buffer| buffer.id() != removed)
                    .map(Buffer::id)
            });
        let Some(fallback) = fallback else {
            return;
        };
        for window in &mut self.windows {
            if window.buffer == removed {
                window.buffer = fallback;
                window.cursor = crate::Cursor { line: 0, col: 0 };
                window.top_line = 0;
                window.left_col = 0;
                window.desired_col = None;
            }
        }
    }

    /// Clean up transient modal state so the global terminal shortcut works
    /// identically from every editor mode (including insert, visual,
    /// operator-pending, and command-line mode).
    fn prepare_for_floating_terminal(&mut self) {
        match self.mode {
            Mode::Insert | Mode::Replace => {
                self.finish_insert();
            }
            Mode::CommandLine => {
                self.cancel_cmdline();
            }
            Mode::Visual(_) => {
                self.input.visual_anchor = None;
            }
            Mode::Normal | Mode::Terminal => {}
        }
        self.input.pending = Pending::None;
        self.input.count = None;
        self.input.register = None;
        self.input.operator = None;
        self.input.insert = None;
    }

    /// Global terminal toggle entry point. The default `Ctrl-\\` binding is
    /// intercepted by the host before mode dispatch and terminal forwarding.
    pub fn global_terminal_toggle(&mut self) -> Vec<EditorAction> {
        let visible = self.floating_terminals.visible().is_some();
        if !visible {
            self.prepare_for_floating_terminal();
        }
        self.toggle_floating_terminal()
    }

    /// View of the visible floating terminal, if any (for rendering/status).
    pub fn floating_terminal(&self) -> Option<FloatingTerminalView> {
        self.floating_terminals.visible().map(|inst| inst.view())
    }

    pub fn floating_terminal_instance(&self, instance: TerminalId) -> Option<FloatingTerminalView> {
        self.floating_terminals
            .get(instance)
            .map(|inst| inst.view())
    }

    /// Toggle the default floating terminal instance.
    pub fn toggle_floating_terminal(&mut self) -> Vec<EditorAction> {
        self.toggle_floating_terminal_instance(DEFAULT_FLOATING_TERMINAL_INSTANCE, None)
    }

    /// Toggle a named floating terminal instance. `command` is used only when
    /// the instance is created or restarted after its process exited.
    pub fn toggle_floating_terminal_instance(
        &mut self,
        instance: TerminalId,
        command: Option<String>,
    ) -> Vec<EditorAction> {
        if let Some(existing) = self.floating_terminals.get(instance).cloned() {
            if existing.visible {
                if let Some(inst) = self.floating_terminals.get_mut(instance) {
                    inst.visible = false;
                }
                self.floating_terminals.active = None;
                let (previous_window, previous_buffer) =
                    (existing.previous_window, existing.previous_buffer);
                self.prepare_for_floating_terminal();
                self.restore_focus_snapshot(previous_window, previous_buffer);
                self.set_mode(Mode::Normal);
                self.log_ui_transition(
                    MessageLevel::Info,
                    "Floating terminal hidden (process preserved; Ctrl-\\ toggles)".to_string(),
                );
                return Vec::new();
            }
            // Hidden: capture the current editor focus, show, and ask the host
            // to focus/resize (or restart if the process had exited).
            let (previous_window, previous_buffer) = self.capture_focus_snapshot();
            let command = existing.command.clone();
            let terminal_id = existing.terminal_id;
            let exited = existing.exited;
            if let Some(inst) = self.floating_terminals.get_mut(instance) {
                inst.visible = true;
                inst.exited = false;
                inst.previous_window = previous_window;
                inst.previous_buffer = previous_buffer;
            }
            if exited {
                self.log_ui_transition(
                    MessageLevel::Info,
                    "Floating terminal restarted after exit".to_string(),
                );
            }
            self.floating_terminals.active = Some(instance);
            self.prepare_for_floating_terminal();
            self.set_mode(Mode::Terminal);
            return vec![
                EditorAction::OpenFloatingTerminal {
                    id: terminal_id,
                    command,
                    cwd: self.cwd.clone(),
                    restart: exited,
                },
                EditorAction::TerminalScroll {
                    id: terminal_id,
                    delta: 0,
                    to_bottom: true,
                },
            ];
        }

        let terminal_id = self.next_terminal_id;
        self.next_terminal_id += 1;
        let buffer_id = self.next_buffer_id;
        self.next_buffer_id += 1;
        let cwd = self.cwd.clone();
        let (previous_window, previous_buffer) = self.capture_focus_snapshot();
        let label = command.clone().unwrap_or_else(|| "$SHELL".to_string());
        let name = format!("term://{}//{}:{}", cwd.display(), terminal_id, label);
        self.buffers
            .push(Buffer::new_terminal(buffer_id, terminal_id, name));
        self.emit(EditorEvent::BufferOpened {
            buffer: buffer_id,
            path: None,
        });
        let inst = FloatingTerminalInstance {
            instance,
            terminal_id,
            buffer_id,
            command: command.clone(),
            visible: true,
            exited: false,
            previous_window,
            previous_buffer,
        };
        self.floating_terminals.instances.insert(instance, inst);
        self.floating_terminals.active = Some(instance);
        self.prepare_for_floating_terminal();
        self.set_mode(Mode::Terminal);
        vec![
            EditorAction::OpenFloatingTerminal {
                id: terminal_id,
                command,
                cwd,
                restart: false,
            },
            EditorAction::TerminalScroll {
                id: terminal_id,
                delta: 0,
                to_bottom: true,
            },
        ]
    }

    /// Open (or focus) the floating terminal for `:terminal [command]`.
    pub fn open_floating_terminal_command(&mut self, command: Option<String>) -> Vec<EditorAction> {
        let instance = DEFAULT_FLOATING_TERMINAL_INSTANCE;
        if let Some(existing) = self.floating_terminals.get(instance).cloned() {
            if existing.visible && !existing.exited {
                let id = existing.terminal_id;
                if command.is_some() {
                    self.notify(
                        MessageLevel::Warning,
                        "Floating terminal already running; use :TerminalClose to restart it"
                            .to_string(),
                    );
                }
                if self.mode != Mode::Terminal {
                    let (previous_window, previous_buffer) = self.capture_focus_snapshot();
                    if let Some(inst) = self.floating_terminals.get_mut(instance) {
                        inst.previous_window = previous_window;
                        inst.previous_buffer = previous_buffer;
                    }
                    self.prepare_for_floating_terminal();
                    self.set_mode(Mode::Terminal);
                    return vec![EditorAction::TerminalScroll {
                        id,
                        delta: 0,
                        to_bottom: true,
                    }];
                }
                return Vec::new();
            }
            if existing.exited {
                // A dead instance should normally already be cleaned up; clear
                // any stale state defensively and reopen a fresh process.
                self.floating_terminals.remove(instance);
                if self.buffer(existing.buffer_id).is_some() {
                    if let Some(index) = self.buffer_index(existing.buffer_id) {
                        self.buffers.remove(index);
                    }
                    self.buffer_options.remove(&existing.buffer_id);
                    self.emit(EditorEvent::BufferClosed {
                        buffer: existing.buffer_id,
                    });
                }
            }
        }
        self.toggle_floating_terminal_instance(instance, command)
    }

    /// Close and terminate the default floating terminal process (separate from hiding).
    pub fn close_floating_terminal(&mut self, force: bool) -> Vec<EditorAction> {
        self.close_floating_terminal_instance(DEFAULT_FLOATING_TERMINAL_INSTANCE, force)
    }

    /// Close and terminate a floating terminal instance (separate from hiding).
    pub fn close_floating_terminal_instance(
        &mut self,
        instance: TerminalId,
        force: bool,
    ) -> Vec<EditorAction> {
        let Some(existing) = self.floating_terminals.get(instance).cloned() else {
            self.log_diagnostic(MessageLevel::Info, "No floating terminal open".to_string());
            return Vec::new();
        };
        let _ = force;
        self.floating_terminals.remove(instance);
        if self.mode == Mode::Terminal {
            self.set_mode(Mode::Normal);
        }
        self.input.pending = Pending::None;
        self.input.count = None;
        self.input.register = None;
        self.input.operator = None;
        self.input.insert = None;
        self.input.visual_anchor = None;
        if let Some(index) = self.buffer_index(existing.buffer_id) {
            self.buffers.remove(index);
        }
        self.buffer_options.remove(&existing.buffer_id);
        self.emit(EditorEvent::BufferClosed {
            buffer: existing.buffer_id,
        });
        self.detach_removed_buffer(existing.buffer_id, existing.previous_buffer);
        self.restore_focus_snapshot(existing.previous_window, existing.previous_buffer);
        self.log_ui_transition(MessageLevel::Info, "Floating terminal closed".to_string());
        vec![EditorAction::CloseTerminal(existing.terminal_id)]
    }

    pub(crate) fn active_floating_terminal_id(&self) -> Option<TerminalId> {
        self.floating_terminals
            .active_visible()
            .map(|inst| inst.terminal_id)
    }

    pub fn floating_terminal_statusline_model(&self) -> Option<crate::StatuslineModel> {
        let inst = self.floating_terminals.visible()?;
        let buffer = self.buffer(inst.buffer_id)?;
        let mut model = self.build_statusline_model(buffer, crate::Cursor { line: 0, col: 0 });
        model.mode = Mode::Terminal;
        model.mode_slug = "terminal";
        model.mode_label = "TERMINAL".to_string();
        Some(model)
    }
}
