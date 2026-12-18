//! Floating terminal instances and toggle lifecycle.
//!
//! The manager is intentionally keyed by instance id so future Rust
//! configuration can register additional instances (`<leader>t1`, `t2`, ...)
//! while the default instance remains the only built-in one.

use crate::editor::Pending;
use crate::{Buffer, BufferId, Editor, EditorAction, EditorEvent, MessageLevel, Mode, TerminalId};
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
        self.instances.get(&active).filter(|inst| inst.visible)
    }

    pub fn visible(&self) -> Option<&FloatingTerminalInstance> {
        self.active_visible()
            .or_else(|| self.instances.values().find(|inst| inst.visible))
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
        if let Some(existing) = self.floating_terminals.get(instance) {
            if existing.visible {
                if let Some(inst) = self.floating_terminals.get_mut(instance) {
                    inst.visible = false;
                }
                self.floating_terminals.active = None;
                self.prepare_for_floating_terminal();
                self.set_mode(Mode::Normal);
                self.notify(
                    MessageLevel::Info,
                    "Floating terminal hidden (process preserved; Ctrl-\\ toggles)".to_string(),
                );
                return Vec::new();
            }
            // Hidden: show and ask the host to focus/resize or restart if exited.
            let (terminal_id, buffer_id, command, exited) = {
                let inst = self
                    .floating_terminals
                    .get_mut(instance)
                    .expect("checked instance");
                inst.visible = true;
                (
                    inst.terminal_id,
                    inst.buffer_id,
                    inst.command.clone(),
                    inst.exited,
                )
            };
            if exited {
                if let Some(inst) = self.floating_terminals.get_mut(instance) {
                    inst.exited = false;
                }
                self.notify(
                    MessageLevel::Info,
                    "Floating terminal restarted after exit".to_string(),
                );
            }
            self.floating_terminals.active = Some(instance);
            self.prepare_for_floating_terminal();
            self.set_mode(Mode::Terminal);
            let _ = buffer_id;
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
        if let Some(existing) = self.floating_terminals.get(instance) {
            if existing.visible {
                let exited = existing.exited;
                let id = existing.terminal_id;
                if command.is_some() && !exited {
                    self.notify(
                        MessageLevel::Warning,
                        "Floating terminal already running; use :TerminalClose to restart it"
                            .to_string(),
                    );
                }
                if self.mode != Mode::Terminal {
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
            self.notify(MessageLevel::Info, "No floating terminal open".to_string());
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
        if let Some(index) = self.buffer_index(existing.buffer_id) {
            self.buffers.remove(index);
        }
        self.buffer_options.remove(&existing.buffer_id);
        self.emit(EditorEvent::BufferClosed {
            buffer: existing.buffer_id,
        });
        self.notify(MessageLevel::Info, "Floating terminal closed".to_string());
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
