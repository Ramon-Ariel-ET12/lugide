use lugide_config::{Options, UiConfig};
use lugide_core::keyhints::compute_editor_key_hints;
use lugide_core::{Editor, EditorAction, MessageLevel, Mode};
use lugide_input::{KeyCode, KeyEvent};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};

static TEMP_SEQ: AtomicU64 = AtomicU64::new(0);

struct TempDir {
    path: PathBuf,
}

impl TempDir {
    fn new(label: &str) -> Self {
        let seq = TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
        let path = std::env::temp_dir().join(format!(
            "lugide-core-test-{}-{}-{}",
            label,
            std::process::id(),
            seq
        ));
        fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &Path {
        &self.path
    }

    fn write(&self, rel: &str, content: &str) -> PathBuf {
        let path = self.path.join(rel);
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).unwrap();
        }
        fs::write(&path, content).unwrap();
        path
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
    }
}

fn ch(c: char) -> KeyEvent {
    KeyEvent::char(c)
}

fn ctrl(c: char) -> KeyEvent {
    KeyEvent::ctrl(c)
}

fn esc() -> KeyEvent {
    KeyEvent::plain(KeyCode::Esc)
}

fn enter() -> KeyEvent {
    KeyEvent::plain(KeyCode::Enter)
}

fn send(editor: &mut Editor, keys: &[KeyEvent]) -> Vec<EditorAction> {
    let mut actions = Vec::new();
    for key in keys {
        actions.extend(editor.handle_key(*key));
    }
    actions
}

fn type_text(editor: &mut Editor, text: &str) -> Vec<EditorAction> {
    let keys: Vec<KeyEvent> = text.chars().map(ch).collect();
    send(editor, &keys)
}

fn command(editor: &mut Editor, text: &str) -> Vec<EditorAction> {
    let mut keys = vec![ch(':')];
    keys.extend(text.chars().map(ch));
    keys.push(enter());
    send(editor, &keys)
}

fn editor_with_file(dir: &TempDir, rel: &str, content: &str) -> Editor {
    let path = dir.write(rel, content);
    let mut editor = Editor::new(Options::default(), dir.path().to_path_buf());
    editor.open_files(&[path]);
    editor.set_view_sizes(&[(editor.active_window_id(), 80, 22)]);
    editor
}

fn goto_line(editor: &mut Editor, line: usize) {
    send(editor, &[ch('g'), ch('g')]);
    for _ in 0..line {
        editor.handle_key(ch('j'));
    }
}

fn goto_line_absolute(editor: &mut Editor, line: usize) {
    let mut keys: Vec<KeyEvent> = (line + 1).to_string().chars().map(ch).collect();
    keys.push(ch('G'));
    send(editor, &keys);
}

#[test]
fn macros_record_playback_count_repeat_recursion_and_undo_group() {
    let dir = TempDir::new("macro");
    let mut editor = Editor::new(Options::default(), dir.path().to_path_buf());
    editor.set_view_sizes(&[(editor.active_window_id(), 80, 22)]);

    // Record: q a i X Esc q
    send(
        &mut editor,
        &[ch('q'), ch('a'), ch('i'), ch('X'), esc(), ch('q')],
    );
    assert!(editor.macro_recording().is_none());
    assert_eq!(editor.macro_keys('a').map(|keys| keys.len()), Some(3));
    assert_eq!(editor.current_buffer().text(), "X");

    // Playback once and twice with a count.
    send(&mut editor, &[ch('@'), ch('a')]);
    assert_eq!(editor.current_buffer().text(), "XX");
    send(&mut editor, &[ch('2'), ch('@'), ch('a')]);
    assert_eq!(editor.current_buffer().text(), "XXXX");

    // Whole playback is one undo group.
    editor.handle_key(ch('u'));
    assert_eq!(editor.current_buffer().text(), "XX");

    // @@ repeats the last macro.
    send(&mut editor, &[ch('@'), ch('@')]);
    assert_eq!(editor.current_buffer().text(), "XXX");

    // Invalid register.
    send(&mut editor, &[ch('q'), ch('1')]);
    assert!(editor.macro_recording().is_none());
    assert!(editor
        .message_history()
        .latest()
        .is_some_and(|msg| msg.text.contains("E354")));

    // Recursive macro: record @b into b, then play @b -> E223, no hang.
    let mut recursive = Editor::new(Options::default(), dir.path().to_path_buf());
    recursive.set_view_sizes(&[(recursive.active_window_id(), 80, 22)]);
    send(
        &mut recursive,
        &[ch('q'), ch('b'), ch('@'), ch('b'), ch('q')],
    );
    send(&mut recursive, &[ch('@'), ch('b')]);
    assert!(recursive
        .message_history()
        .latest()
        .is_some_and(|msg| msg.text.contains("E223")));
    recursive.handle_key(ch('i'));
    recursive.handle_key(ch('Z'));
    recursive.handle_key(esc());
    assert_eq!(recursive.current_buffer().text(), "Z");
}

#[test]
fn multicursor_select_next_replace_all_unicode_and_undo() {
    let dir = TempDir::new("multicursor");
    let mut editor = editor_with_file(&dir, "words.txt", "foo bar foo\nfoo baz\n");
    assert_eq!(editor.current_window().cursor().line, 0);
    assert_eq!(editor.current_window().cursor().col, 0);

    send(&mut editor, &[ctrl('n')]);
    assert!(editor.multicursor_active());
    assert_eq!(editor.multicursor_cursors().len(), 1);
    send(&mut editor, &[ctrl('n')]);
    assert_eq!(editor.multicursor_cursors().len(), 2);

    editor.handle_key(ch('i'));
    assert_eq!(editor.mode(), Mode::Insert);
    type_text(&mut editor, "REP");
    editor.handle_key(esc());
    assert_eq!(editor.current_buffer().text(), "REP bar REP\nfoo baz");

    editor.handle_key(ch('u'));
    assert_eq!(editor.current_buffer().text(), "foo bar foo\nfoo baz");
    assert!(!editor.multicursor_active());

    // Select all matching occurrences and edit them simultaneously.
    let mut editor = editor_with_file(&dir, "unicode.txt", "é x é y é\n");
    send(&mut editor, &[ctrl('n')]);
    editor.multicursor_select_all();
    assert_eq!(editor.multicursor_cursors().len(), 3);
    editor.handle_key(ch('i'));
    editor.handle_key(ch('Ω'));
    editor.handle_key(esc());
    assert_eq!(editor.current_buffer().text(), "Ω x Ω y Ω");
}

#[test]
fn directory_buffer_navigation_edit_create_rename_move_delete_confirm_and_copy() {
    let dir = TempDir::new("dirbuf");
    fs::create_dir_all(dir.path().join("dir1")).unwrap();
    dir.write("dir1/inner.txt", "inner");
    dir.write("a.txt", "a");
    dir.write("b.txt", "b");
    dir.write(".secret", "hidden");
    let mut editor = Editor::new(Options::default(), dir.path().to_path_buf());
    editor.set_view_sizes(&[(editor.active_window_id(), 100, 25)]);
    editor.open_path(dir.path()).unwrap();
    assert!(editor.current_buffer().is_directory());
    assert_eq!(
        editor.current_buffer().text(),
        "dir1/\na.txt\nb.txt\n".trim_end_matches('\n')
    );

    // Open directory entry with l, go back with h.
    editor.handle_key(ch('l'));
    assert!(editor.current_buffer().is_directory());
    assert_eq!(
        editor
            .current_buffer()
            .path()
            .unwrap()
            .canonicalize()
            .unwrap(),
        dir.path().join("dir1").canonicalize().unwrap()
    );
    editor.handle_key(ch('h'));
    assert_eq!(
        editor
            .current_buffer()
            .path()
            .unwrap()
            .canonicalize()
            .unwrap(),
        dir.path().canonicalize().unwrap()
    );

    // Hidden files are hidden by default and toggled with '.'.
    assert!(!editor.current_buffer().text().contains(".secret"));
    editor.handle_key(ch('.'));
    assert!(editor.current_buffer().text().contains(".secret"));
    editor.handle_key(ch('.'));
    assert!(!editor.current_buffer().text().contains(".secret"));

    // Copy selected entry through the directory command.
    goto_line(&mut editor, 1); // dir1/ line0, a.txt line1
    command(&mut editor, "DirectoryCopy copied.txt");
    assert_eq!(
        fs::read_to_string(dir.path().join("copied.txt")).unwrap(),
        "a"
    );

    // Create a new file by editing the buffer and applying with :w.
    let last_line = editor.current_buffer().line_count().saturating_sub(1);
    goto_line(&mut editor, last_line);
    editor.handle_key(ch('a'));
    type_text(&mut editor, "new.txt");
    editor.handle_key(esc());
    command(&mut editor, "w");
    assert!(dir.path().join("new.txt").is_file());
    assert!(!editor.current_buffer().is_modified());

    // Rename a.txt -> renamed.txt by editing its line.
    let lines: Vec<String> = editor
        .current_buffer()
        .text()
        .lines()
        .map(str::to_string)
        .collect();
    let a_line = lines.iter().position(|line| line == "a.txt").unwrap();
    goto_line(&mut editor, a_line);
    editor.handle_key(ch('A'));
    editor.handle_key(ctrl('u'));
    editor.handle_key(ctrl('u'));
    type_text(&mut editor, "renamed.txt");
    editor.handle_key(esc());
    command(&mut editor, "w");
    assert!(!dir.path().join("a.txt").exists());
    assert!(dir.path().join("renamed.txt").is_file());

    // Move renamed.txt into dir1 by changing its destination path.
    let lines: Vec<String> = editor
        .current_buffer()
        .text()
        .lines()
        .map(str::to_string)
        .collect();
    let renamed_line = lines.iter().position(|line| line == "renamed.txt").unwrap();
    goto_line(&mut editor, renamed_line);
    editor.handle_key(ch('A'));
    editor.handle_key(ctrl('u'));
    editor.handle_key(ctrl('u'));
    type_text(&mut editor, "dir1/moved.txt");
    editor.handle_key(esc());
    command(&mut editor, "w");
    assert!(!dir.path().join("renamed.txt").exists());
    assert_eq!(
        fs::read_to_string(dir.path().join("dir1/moved.txt")).unwrap(),
        "a"
    );

    // Rename with the contextual r key (insert at end, Ctrl-U clears, :w).
    let lines: Vec<String> = editor
        .current_buffer()
        .text()
        .lines()
        .map(str::to_string)
        .collect();
    let copied_line = lines.iter().position(|line| line == "copied.txt").unwrap();
    goto_line(&mut editor, copied_line);
    editor.handle_key(ch('r'));
    assert_eq!(editor.mode(), Mode::Insert);
    editor.handle_key(ctrl('u'));
    type_text(&mut editor, "renamed_copied.txt");
    editor.handle_key(esc());
    command(&mut editor, "w");
    assert!(!dir.path().join("copied.txt").exists());
    assert!(dir.path().join("renamed_copied.txt").is_file());

    // Opening a file entry with l opens it in a normal text buffer.
    let lines: Vec<String> = editor
        .current_buffer()
        .text()
        .lines()
        .map(str::to_string)
        .collect();
    let new_line = lines.iter().position(|line| line == "new.txt").unwrap();
    goto_line(&mut editor, new_line);
    editor.handle_key(ch('l'));
    assert!(!editor.current_buffer().is_directory());
    assert_eq!(
        editor
            .current_buffer()
            .path()
            .unwrap()
            .canonicalize()
            .unwrap(),
        dir.path().join("new.txt").canonicalize().unwrap()
    );
    // Return to the directory buffer for deletion checks.
    goto_line(&mut editor, 0);
    let dir_normalized = dir.path().canonicalize().unwrap();
    let dir_id = editor
        .buffers()
        .iter()
        .find(|buffer| {
            buffer.is_directory()
                && buffer
                    .path()
                    .is_some_and(|path| path.canonicalize().ok() == Some(dir_normalized.clone()))
        })
        .map(|buffer| buffer.id())
        .unwrap();
    editor.focus_buffer(dir_id);

    // Delete b.txt: :w asks for confirmation, n preserves, y deletes.
    let lines: Vec<String> = editor
        .current_buffer()
        .text()
        .lines()
        .map(str::to_string)
        .collect();
    let b_line = lines.iter().position(|line| line == "b.txt").unwrap();
    goto_line(&mut editor, b_line);
    editor.handle_key(ch('d'));
    command(&mut editor, "w");
    assert!(dir.path().join("b.txt").is_file());
    assert!(editor.confirm_prompt().is_some());
    editor.handle_key(ch('n'));
    assert!(editor.confirm_prompt().is_none());
    assert!(dir.path().join("b.txt").is_file());
    command(&mut editor, "w");
    assert!(editor.confirm_prompt().is_some());
    editor.handle_key(ch('y'));
    assert!(!dir.path().join("b.txt").exists());
    assert_eq!(editor.mode(), Mode::Normal);
}

#[test]
fn syntax_highlighting_detection_and_folding_navigation() {
    let dir = TempDir::new("syntax");
    let source = "fn main() {\n    let x = 1;\n    println!(\"{x}\");\n}\nlet after = 2;\n";
    let mut editor = editor_with_file(&dir, "main.rs", source);
    assert_eq!(editor.current_buffer().language().name(), "rust");
    let spans = editor.current_buffer().syntax_line_spans(0);
    assert!(!spans.is_empty(), "expected cached syntax highlights");
    let folds = editor.current_buffer().syntax_folds();
    assert!(folds
        .iter()
        .any(|fold| fold.start_line == 0 && fold.end_line >= 3));

    // za closes the function fold; j skips hidden lines.
    send(&mut editor, &[ch('z'), ch('a')]);
    assert!(editor.current_buffer().closed_fold_at(0).is_some());
    editor.handle_key(ch('j'));
    assert!(
        editor.current_window().cursor().line >= 4,
        "cursor should jump past closed fold, got {:?}",
        editor.current_window().cursor()
    );
    // zo opens it; zM closes all and zR opens all.
    goto_line(&mut editor, 0);
    send(&mut editor, &[ch('z'), ch('o')]);
    assert!(editor.current_buffer().closed_fold_at(0).is_none());
    send(&mut editor, &[ch('z'), ch('M')]);
    assert!(editor.current_buffer().closed_fold_at(0).is_some());
    send(&mut editor, &[ch('z'), ch('R')]);
    assert!(editor.current_buffer().closed_fold_at(0).is_none());

    // Syntax-disabled option does not remove cached buffer data, but the
    // renderer checks opts.syntax; verify option itself is configurable.
    command(&mut editor, "set nosyntax");
    assert!(!editor.effective_options(editor.active_window_id()).syntax);
}

#[test]
fn clipboard_plus_register_emits_async_actions_and_applies_paste() {
    let dir = TempDir::new("clip");
    let mut editor = editor_with_file(&dir, "lines.txt", "line1\nline2\n");
    let actions = send(&mut editor, &[ch('"'), ch('+'), ch('y'), ch('y')]);
    assert!(actions.iter().any(|action| matches!(
        action,
        EditorAction::ClipboardCopy {
            register: '+',
            text,
            linewise: true
        } if text == "line1\n"
    )));

    let actions = send(&mut editor, &[ch('"'), ch('+'), ch('p')]);
    assert!(actions.iter().any(|action| matches!(
        action,
        EditorAction::ClipboardPaste {
            register: '+',
            before: false,
            count: 1,
            visual: None
        }
    )));
    editor.apply_clipboard_paste('+', false, 1, None, "pasted\n".to_string());
    assert_eq!(editor.current_buffer().text(), "line1\npasted\nline2");

    // Visual paste with a system register emits a visual clipboard request and
    // applies the fetched text through the same transactional path.
    let dir2 = TempDir::new("clip-visual");
    let mut visual = editor_with_file(&dir2, "v.txt", "hello");
    send(&mut visual, &[ch('v'), ch('l'), ch('"'), ch('+')]);
    // The action is emitted during the final p.
    let action = send(&mut visual, &[ch('p')]);
    assert!(action.iter().any(|a| matches!(
        a,
        EditorAction::ClipboardPaste {
            visual: Some(_),
            register: '+',
            ..
        }
    )));
    visual.apply_clipboard_paste(
        '+',
        false,
        1,
        Some(lugide_core::VisualSelection {
            kind: lugide_core::VisualKind::Char,
            anchor: lugide_core::Cursor { line: 0, col: 0 },
            cursor: lugide_core::Cursor { line: 0, col: 1 },
        }),
        "X".to_string(),
    );
    assert_eq!(visual.current_buffer().text(), "Xllo");
}

#[test]
fn smart_indent_adds_a_level_and_dedents_closing_brace() {
    let dir = TempDir::new("indent");
    let mut editor = editor_with_file(&dir, "indent.rs", "fn main() {\n");
    send(&mut editor, &[ch('A'), enter()]);
    type_text(&mut editor, "x");
    editor.handle_key(enter());
    type_text(&mut editor, "}");
    editor.handle_key(esc());
    assert_eq!(editor.current_buffer().text(), "fn main() {\n    x\n}");
}

#[test]
fn message_history_bounded_dedup_messages_and_clear() {
    let dir = TempDir::new("messages");
    let mut editor = Editor::new(Options::default(), dir.path().to_path_buf());
    editor.notify(MessageLevel::Warning, "careful");
    editor.notify(MessageLevel::Warning, "careful");
    editor.notify(MessageLevel::Error, "boom");
    assert_eq!(editor.message_history().len(), 2);
    assert_eq!(
        editor
            .message_history()
            .latest()
            .map(|entry| entry.text.as_str()),
        Some("boom")
    );

    let actions = command(&mut editor, "messages");
    assert!(actions.iter().any(|action| matches!(
        action,
        EditorAction::OpenPager { title, content } if title == "Messages" && content.contains("boom") && content.contains("careful")
    )));
    command(&mut editor, "messages clear");
    assert!(editor.message_history().is_empty());
}

#[test]
fn wrapping_navigation_j_and_half_page_respect_visual_rows() {
    let dir = TempDir::new("wrap");
    let opts = Options {
        number: false,
        relativenumber: false,
        wrap: true,
        scrolloff: 0,
        tabstop: 4,
        ..Options::default()
    };
    let path = dir.write(
        "long.txt",
        "0123456789abcdef\nshort\nanotherverylonglinethatwraps\n",
    );
    let mut editor = Editor::new(opts, dir.path().to_path_buf());
    editor.open_files(&[path]);
    let wid = editor.active_window_id();
    editor.set_view_sizes(&[(wid, 8, 5)]);

    editor.handle_key(ch('j'));
    assert_eq!(editor.current_window().cursor().line, 0);
    assert_eq!(editor.current_window().cursor().col, 8);
    editor.handle_key(ch('j'));
    assert_eq!(editor.current_window().cursor().line, 1);

    // Ctrl-D moves by visual rows in the wrapped view.
    goto_line(&mut editor, 0);
    editor.handle_key(ctrl('d'));
    assert!(editor.current_window().cursor().line > 0 || editor.current_window().cursor().col >= 8);

    // Resize to a narrower width and make sure cursor stays visible.
    editor.set_view_sizes(&[(wid, 4, 4)]);
    assert!(editor.current_window().top_line() <= editor.current_window().cursor().line);
}

#[test]
fn directory_buffer_startup_discard_collisions_and_line_delete() {
    let dir = TempDir::new("dir-oil-extra");
    dir.write("a.txt", "a");
    dir.write("b.txt", "b");
    fs::create_dir_all(dir.path().join("sub")).unwrap();
    let mut editor = Editor::new(Options::default(), dir.path().to_path_buf());
    editor.open_files(&[dir.path().to_path_buf()]);
    assert!(editor.current_buffer().is_directory());
    assert!(editor.current_buffer().text().contains("a.txt"));

    let add_line = |editor: &mut Editor, text: &str| {
        let last = editor.current_buffer().line_count().saturating_sub(1);
        goto_line(editor, last);
        editor.handle_key(ch('a'));
        type_text(editor, text);
        editor.handle_key(esc());
    };
    add_line(&mut editor, "newfile.txt");
    add_line(&mut editor, "newdir/");
    command(&mut editor, "w");
    assert!(dir.path().join("newfile.txt").is_file());
    assert!(dir.path().join("newdir").is_dir());
    assert!(!editor.current_buffer().is_modified());

    // Create a second file via a new entry and delete it by removing its line.
    add_line(&mut editor, "remove_me.txt");
    command(&mut editor, "w");
    assert!(dir.path().join("remove_me.txt").is_file());
    let lines: Vec<String> = editor
        .current_buffer()
        .text()
        .lines()
        .map(str::to_string)
        .collect();
    let remove_line = lines
        .iter()
        .position(|line| line == "remove_me.txt")
        .unwrap();
    goto_line(&mut editor, remove_line);
    editor.handle_key(ch('d'));
    command(&mut editor, "w");
    assert!(editor.confirm_prompt().is_some());
    editor.handle_key(ch('y'));
    assert!(!dir.path().join("remove_me.txt").exists());

    // Move an entry into another directory by editing its destination path.
    let lines: Vec<String> = editor
        .current_buffer()
        .text()
        .lines()
        .map(str::to_string)
        .collect();
    let a_line = lines.iter().position(|line| line == "a.txt").unwrap();
    goto_line(&mut editor, a_line);
    editor.handle_key(ch('A'));
    editor.handle_key(ctrl('u'));
    editor.handle_key(ctrl('u'));
    type_text(&mut editor, "sub/moved.txt");
    editor.handle_key(esc());
    command(&mut editor, "w");
    assert!(!dir.path().join("a.txt").exists());
    assert_eq!(
        fs::read_to_string(dir.path().join("sub/moved.txt")).unwrap(),
        "a"
    );

    // Discard pending changes with :e! and verify the filesystem is untouched.
    add_line(&mut editor, "never_created.txt");
    assert!(editor.current_buffer().is_modified());
    command(&mut editor, "e!");
    assert!(!editor.current_buffer().is_modified());
    assert!(!dir.path().join("never_created.txt").exists());
    assert!(!editor.current_buffer().text().contains("never_created.txt"));

    // Unsaved edits block navigation to parent/entry until saved or discarded.
    add_line(&mut editor, "pending.txt");
    goto_line(&mut editor, 0);
    editor.handle_key(ch('l'));
    assert!(editor.current_buffer().is_directory());
    assert!(editor.current_buffer().is_modified());
    assert!(editor
        .message_history()
        .latest()
        .is_some_and(|msg| msg.text.contains("E37")));
    editor.handle_key(ch('h'));
    assert!(editor.current_buffer().is_directory());
    assert!(editor
        .message_history()
        .latest()
        .is_some_and(|m| m.text.contains("E37")));
    command(&mut editor, "e!");
    assert!(!dir.path().join("pending.txt").exists());

    // Collision failure preserves the pending buffer content for correction.
    let lines: Vec<String> = editor
        .current_buffer()
        .text()
        .lines()
        .map(str::to_string)
        .collect();
    let b_line = lines.iter().position(|line| line == "b.txt").unwrap();
    goto_line(&mut editor, b_line);
    editor.handle_key(ch('A'));
    editor.handle_key(ctrl('u'));
    editor.handle_key(ctrl('u'));
    type_text(&mut editor, "sub/moved.txt");
    editor.handle_key(esc());
    command(&mut editor, "w");
    assert!(editor.current_buffer().is_modified());
    assert!(editor.current_buffer().text().contains("sub/moved.txt"));
    assert!(dir.path().join("b.txt").exists());
    assert!(dir.path().join("sub/moved.txt").exists());

    // Invalid path failure preserves pending changes and creates nothing.
    command(&mut editor, "e!");
    add_line(&mut editor, "../escape.txt");
    command(&mut editor, "w");
    assert!(editor.current_buffer().is_modified());
    assert!(editor.current_buffer().text().contains("../escape.txt"));
    assert!(!dir.path().join("../escape.txt").exists());
    command(&mut editor, "e!");
    assert!(!editor.current_buffer().is_modified());
}

#[test]
fn floating_terminal_toggle_lifecycle_ex_commands_and_statusline() {
    let dir = TempDir::new("float");
    let mut editor = Editor::new(Options::default(), dir.path().to_path_buf());
    let actions = editor.toggle_floating_terminal();
    assert_eq!(editor.mode(), Mode::Terminal);
    let view = editor
        .floating_terminal()
        .expect("visible floating terminal");
    assert!(view.visible && !view.exited);
    assert!(actions.iter().any(|action| matches!(
        action,
        EditorAction::OpenFloatingTerminal { id, restart: false, .. } if *id == view.terminal_id
    )));
    let terminal_id = view.terminal_id;
    let buffer_id = view.buffer_id;
    assert_eq!(
        editor.buffer(buffer_id).and_then(|b| b.terminal_id()),
        Some(terminal_id)
    );
    assert!(editor
        .buffer(buffer_id)
        .is_some_and(|b| b.display_name().starts_with("term://")));

    // Input in Terminal mode routes to the floating terminal instance.
    let actions = editor.handle_key(ch('x'));
    assert!(actions.iter().any(|action| matches!(
        action,
        EditorAction::TerminalInput { id, keys } if *id == terminal_id && keys == &[ch('x')]
    )));

    // Hide: process preserved, buffer preserved, returns to Normal.
    let actions = editor.toggle_floating_terminal();
    assert!(actions.is_empty());
    assert_eq!(editor.mode(), Mode::Normal);
    assert!(editor.floating_terminal().is_none());
    assert!(editor.buffer(buffer_id).is_some());

    // Reopen: same instance/terminal id, no restart requested.
    let actions = editor.toggle_floating_terminal();
    assert!(actions.iter().any(|action| matches!(
        action,
        EditorAction::OpenFloatingTerminal { id, restart: false, .. } if *id == terminal_id
    )));
    assert_eq!(
        editor
            .floating_terminal()
            .map(|v| (v.terminal_id, v.buffer_id)),
        Some((terminal_id, buffer_id))
    );
    assert_eq!(
        editor
            .buffers()
            .iter()
            .filter(|b| b.terminal_id().is_some())
            .count(),
        1
    );

    // Process exit code 0 closes the floating panel, cleans up buffer/references,
    // returns to Normal, and ensures reopening creates a fresh instance/process.
    let cleanup = editor.on_terminal_exit(terminal_id, Some(0));
    assert!(cleanup.iter().any(|action| matches!(
        action,
        EditorAction::CloseTerminal(id) if *id == terminal_id
    )));
    assert_eq!(editor.mode(), Mode::Normal);
    assert!(editor.floating_terminal().is_none());
    assert!(editor.buffer(buffer_id).is_none());
    assert!(editor
        .message_history()
        .latest()
        .is_some_and(|msg| msg.text.contains("status 0")));
    let actions = editor.toggle_floating_terminal();
    assert!(actions.iter().any(|action| matches!(
        action,
        EditorAction::OpenFloatingTerminal { id, restart: false, .. } if *id != terminal_id
    )));
    let reopened = editor.floating_terminal().expect("fresh floating terminal");
    assert_ne!(reopened.terminal_id, terminal_id);
    let reopened_id = reopened.terminal_id;
    let reopened_buffer = reopened.buffer_id;
    let model = editor
        .floating_terminal_statusline_model()
        .expect("terminal statusline model");
    assert_eq!(model.mode_label, "TERMINAL");
    assert_eq!(model.buffer_kind.as_str(), "terminal");
    assert!(model.context.as_deref().unwrap_or("").contains("Terminal"));

    // Nonzero exit behaves the same and records a warning message.
    let cleanup = editor.on_terminal_exit(reopened_id, Some(2));
    assert!(cleanup.iter().any(|action| matches!(
        action,
        EditorAction::CloseTerminal(id) if *id == reopened_id
    )));
    assert!(editor.floating_terminal().is_none());
    assert!(editor.buffer(reopened_buffer).is_none());
    assert_eq!(editor.mode(), Mode::Normal);
    assert!(editor
        .message_history()
        .latest()
        .is_some_and(|msg| msg.text.contains("status 2")));

    // Closing terminates separately from hiding and removes the buffer.
    let actions = editor.toggle_floating_terminal();
    let reopen_id = editor.floating_terminal().unwrap().terminal_id;
    assert!(actions.iter().any(|action| matches!(
        action,
        EditorAction::OpenFloatingTerminal { id, .. } if *id == reopen_id
    )));
    let actions = editor.close_floating_terminal(false);
    assert!(actions.iter().any(|action| matches!(
        action,
        EditorAction::CloseTerminal(id) if *id == reopen_id
    )));
    assert!(editor.floating_terminal().is_none());
    assert_eq!(editor.mode(), Mode::Normal);

    // Ex commands open with an optional command, toggle, and close.
    let actions = editor.execute_ex_text("terminal echo float_probe");
    assert!(actions.iter().any(|action| matches!(
        action,
        EditorAction::OpenFloatingTerminal { command: Some(cmd), restart: false, .. }
            if cmd == "echo float_probe"
    )));
    let second_id = editor.floating_terminal().unwrap().terminal_id;
    assert_ne!(second_id, terminal_id);
    editor.execute_ex_text("TerminalToggle");
    assert!(editor.floating_terminal().is_none());
    assert_eq!(editor.mode(), Mode::Normal);
    editor.execute_ex_text("TerminalToggle");
    assert!(editor.floating_terminal().is_some());
    assert_eq!(editor.mode(), Mode::Terminal);
    editor.execute_ex_text("TerminalClose");
    assert!(editor.floating_terminal().is_none());
    assert_eq!(editor.mode(), Mode::Normal);

    // Named future instances are managed independently.
    let actions = editor.toggle_floating_terminal_instance(2, Some("top".to_string()));
    assert!(actions.iter().any(|action| matches!(
        action,
        EditorAction::OpenFloatingTerminal { command: Some(cmd), .. } if cmd == "top"
    )));
    assert_eq!(editor.floating_terminal().unwrap().instance, 2);
    let second_terminal = editor.floating_terminal().unwrap().terminal_id;
    editor.close_floating_terminal_instance(2, false);
    assert!(editor.floating_terminal().is_none());
    let _ = second_terminal;
}

#[test]
fn statusline_model_tracks_modes_buffers_search_selection_and_readonly() {
    let dir = TempDir::new("statusline");
    let path = dir.write("main.rs", "fn main() {}\n// main\n");
    let mut editor = Editor::new(Options::default(), dir.path().to_path_buf());
    editor.open_files(&[path]);
    let wid = editor.active_window_id();
    editor.set_view_sizes(&[(wid, 100, 24)]);
    let model = editor.statusline_model(wid).unwrap();
    assert_eq!(model.buffer_kind.as_str(), "file");
    assert_eq!(model.filename, "main.rs");
    assert_eq!(model.path, ".");
    assert_eq!(model.filetype, "rust");
    assert_eq!((model.line, model.col), (1, 1));
    assert_eq!(model.line_count, 2);
    assert_eq!(model.encoding, "UTF-8");
    assert_eq!(model.line_ending, "LF");
    assert!(!model.modified && !model.readonly);
    assert!(!model.search_active() && !model.selection_active());

    editor.handle_key(ch('i'));
    type_text(&mut editor, "X");
    editor.handle_key(esc());
    let model = editor.statusline_model(wid).unwrap();
    assert!(model.modified);
    assert!(!editor.statusline_model(wid).unwrap().readonly);

    // Search result count reflects real matches in the buffer.
    send(
        &mut editor,
        &[ch('/'), ch('m'), ch('a'), ch('i'), ch('n'), enter()],
    );
    let model = editor.statusline_model(wid).unwrap();
    assert_eq!(model.search_pattern.as_deref(), Some("main"));
    assert_eq!(model.search_count, 2);
    assert!(model.search_active());

    // Visual selection and mode changes are reported.
    send(&mut editor, &[ch('v'), ch('j')]);
    let model = editor.statusline_model(wid).unwrap();
    assert_eq!(model.mode_label, "VISUAL");
    assert!(
        model.selection.as_deref().unwrap_or("").contains("V-LINE")
            || model.selection.as_deref().unwrap_or("").contains("VISUAL")
    );
    editor.handle_key(esc());

    // Directory buffer context.
    let sub = dir.path().join("sub");
    fs::create_dir_all(&sub).unwrap();
    fs::write(sub.join("entry.txt"), "x").unwrap();
    editor.open_files(std::slice::from_ref(&sub));
    let model = editor.statusline_model(editor.active_window_id()).unwrap();
    assert_eq!(model.buffer_kind.as_str(), "directory");
    assert_eq!(model.filetype, "directory");
    assert!(model.context.as_deref().unwrap_or("").contains("[dir]"));

    // Read-only file state is read from real permissions.
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let ro_path = dir.write("readonly.txt", "ro\n");
        let mut perms = fs::metadata(&ro_path).unwrap().permissions();
        perms.set_mode(0o444);
        fs::set_permissions(&ro_path, perms).unwrap();
        editor.open_files(std::slice::from_ref(&ro_path));
        let model = editor.statusline_model(editor.active_window_id()).unwrap();
        assert!(model.readonly);
        let mut restore = fs::metadata(&ro_path).unwrap().permissions();
        restore.set_mode(0o644);
        fs::set_permissions(&ro_path, restore).unwrap();
    }
}

#[test]
fn native_prefix_hints_cover_window_g_z_operator_text_objects_and_modes() {
    let dir = TempDir::new("native-hints");
    let mut editor = editor_with_file(&dir, "text.txt", "alpha beta\ngamma delta\nline three\n");
    assert!(compute_editor_key_hints(&editor).is_none());
    editor.handle_key(ch('h'));
    assert!(compute_editor_key_hints(&editor).is_none());

    // g prefix with native continuations, then execute gg and clear hints.
    editor.handle_key(ch('g'));
    let hints = compute_editor_key_hints(&editor).expect("g hints");
    assert_eq!(hints.mode, lugide_input::MapMode::Normal);
    assert_eq!(hints.prefix, "g");
    for key in ["g", "J", "j", "k"] {
        assert!(
            hints.entries.iter().any(|e| e.next_key == key),
            "missing g {key}"
        );
    }
    editor.handle_key(ch('g'));
    assert!(compute_editor_key_hints(&editor).is_none());
    assert_eq!(editor.current_window().cursor().line, 0);

    // Ctrl+w native window prefix.
    editor.handle_key(ctrl('w'));
    let hints = compute_editor_key_hints(&editor).expect("C-w hints");
    assert_eq!(hints.prefix, "<C-w>");
    for key in [
        "w", "p", "h", "j", "k", "l", "c", "q", "o", "s", "v", "+", "=",
    ] {
        assert!(
            hints.entries.iter().any(|e| e.next_key == key),
            "missing C-w {key}"
        );
    }
    editor.handle_key(esc());
    assert!(compute_editor_key_hints(&editor).is_none());

    // z native prefix (fold commands enabled by default).
    editor.handle_key(ch('z'));
    let hints = compute_editor_key_hints(&editor).expect("z hints");
    assert_eq!(hints.prefix, "z");
    for key in ["z", "t", "b", "a", "o", "c", "R", "M", "j", "k"] {
        assert!(
            hints.entries.iter().any(|e| e.next_key == key),
            "missing z {key}"
        );
    }
    editor.handle_key(esc());
    assert!(compute_editor_key_hints(&editor).is_none());

    // Operator-pending and text-object prefixes.
    editor.handle_key(ch('d'));
    let hints = compute_editor_key_hints(&editor).expect("d hints");
    assert_eq!(hints.prefix, "d");
    assert!(hints.entries.iter().any(|e| e.next_key == "d"));
    assert!(hints.entries.iter().any(|e| e.next_key == "i"));
    editor.handle_key(ch('i'));
    let hints = compute_editor_key_hints(&editor).expect("di hints");
    assert_eq!(hints.prefix, "di");
    for key in ["w", "(", "[", "{", "\"", "'"] {
        assert!(
            hints.entries.iter().any(|e| e.next_key == key),
            "missing di {key}"
        );
    }
    editor.handle_key(esc());
    assert!(compute_editor_key_hints(&editor).is_none());

    // Visual g prefix and insert Ctrl-r prefix.
    editor.handle_key(ch('v'));
    editor.handle_key(ch('g'));
    let hints = compute_editor_key_hints(&editor).expect("visual g hints");
    assert_eq!(hints.mode, lugide_input::MapMode::Visual);
    assert_eq!(hints.prefix, "g");
    assert!(hints.entries.iter().any(|e| e.next_key == "g"));
    editor.handle_key(esc());
    editor.handle_key(esc());
    assert_eq!(editor.mode(), Mode::Normal);

    editor.handle_key(ch('i'));
    editor.handle_key(ctrl('r'));
    let hints = compute_editor_key_hints(&editor).expect("insert register hints");
    assert_eq!(hints.mode, lugide_input::MapMode::Insert);
    assert_eq!(hints.prefix, "<C-r>");
    assert!(hints.entries.iter().any(|e| e.next_key == "a-z"));
    editor.handle_key(esc());
    editor.handle_key(esc());

    // Parameter-taking native prefixes also expose continuations.
    for (key, prefix, expected) in [
        ('"', "\"", "a-z"),
        ('f', "f", "<char>"),
        ('r', "r", "<char>"),
        ('q', "q", "a-z"),
        ('@', "@", "a-z"),
    ] {
        editor.handle_key(ch(key));
        let hints = compute_editor_key_hints(&editor).expect("parameter prefix hints");
        assert_eq!(hints.prefix, prefix);
        assert!(
            hints.entries.iter().any(|entry| entry.next_key == expected),
            "missing {expected} for {prefix}"
        );
        editor.handle_key(esc());
        assert!(compute_editor_key_hints(&editor).is_none());
    }
}

#[test]
fn global_terminal_toggle_works_from_every_editor_mode() {
    let dir = TempDir::new("global-terminal");
    let mut editor = editor_with_file(&dir, "file.txt", "hello\n");

    // Normal -> open, hide, reopen same instance without a new process request.
    let actions = editor.global_terminal_toggle();
    assert!(matches!(
        actions.first(),
        Some(EditorAction::OpenFloatingTerminal { restart: false, .. })
    ));
    assert!(editor.floating_terminal().is_some());
    assert_eq!(editor.mode(), Mode::Terminal);
    let id = editor.floating_terminal().unwrap().terminal_id;
    assert!(editor.global_terminal_toggle().is_empty());
    assert!(editor.floating_terminal().is_none());
    assert_eq!(editor.mode(), Mode::Normal);
    let reopen = editor.global_terminal_toggle();
    assert!(matches!(
        reopen.first(),
        Some(EditorAction::OpenFloatingTerminal { restart: false, .. })
    ));
    assert_eq!(editor.floating_terminal().unwrap().terminal_id, id);
    assert!(editor.global_terminal_toggle().is_empty());

    // Insert mode: toggle out and back to Normal cleanly, preserving edits.
    editor.handle_key(ch('i'));
    type_text(&mut editor, "XY");
    assert_eq!(editor.mode(), Mode::Insert);
    let actions = editor.global_terminal_toggle();
    assert!(matches!(
        actions.first(),
        Some(EditorAction::OpenFloatingTerminal { .. })
    ));
    assert_eq!(editor.mode(), Mode::Terminal);
    editor.global_terminal_toggle();
    assert_eq!(editor.mode(), Mode::Normal);
    assert_eq!(editor.current_buffer().text(), "XYhello");

    // Visual mode.
    editor.handle_key(ch('v'));
    assert!(matches!(editor.mode(), Mode::Visual(_)));
    editor.global_terminal_toggle();
    assert_eq!(editor.mode(), Mode::Terminal);
    editor.global_terminal_toggle();
    assert_eq!(editor.mode(), Mode::Normal);

    // Operator-pending mode (d waits for a motion/object).
    let before = editor.current_buffer().text();
    editor.handle_key(ch('d'));
    editor.global_terminal_toggle();
    assert_eq!(editor.mode(), Mode::Terminal);
    editor.global_terminal_toggle();
    assert_eq!(editor.mode(), Mode::Normal);
    assert_eq!(editor.current_buffer().text(), before);
    assert!(!editor.has_native_prefix());

    // Command-line mode, including pending search preview cleanup.
    editor.handle_key(ch(':'));
    type_text(&mut editor, "abc");
    assert_eq!(editor.mode(), Mode::CommandLine);
    editor.global_terminal_toggle();
    assert_eq!(editor.mode(), Mode::Terminal);
    assert!(editor.cmdline().is_none());
    editor.global_terminal_toggle();
    assert_eq!(editor.mode(), Mode::Normal);
    assert!(editor.cmdline().is_none());

    editor.handle_key(ch('/'));
    type_text(&mut editor, "no-such-text");
    let origin = editor.current_window().cursor();
    editor.global_terminal_toggle();
    assert!(editor.cmdline().is_none());
    editor.global_terminal_toggle();
    assert_eq!(editor.current_window().cursor(), origin);
}

#[test]
fn cmdline_completion_and_incremental_search_preview() {
    let dir = TempDir::new("cmdline-ui");
    let mut editor = editor_with_file(&dir, "search.txt", "alpha one\nbeta two\nbeta three\n");
    send(&mut editor, &[ch(':'), ch('m'), ch('e'), ch('s')]);
    let completions = editor.cmdline_completions();
    assert!(completions.iter().any(|name| name == "messages"));
    editor.handle_key(KeyCode::Tab.into_key());
    let text = editor.cmdline().unwrap().text.clone();
    assert!(text == "messages" || text.contains("messages"));
    editor.handle_key(esc());
    assert_eq!(editor.mode(), Mode::Normal);
    assert!(editor.cmdline().is_none());

    let origin = editor.current_window().cursor();
    send(&mut editor, &[ch('/'), ch('b'), ch('e'), ch('t'), ch('a')]);
    let feedback = editor.cmdline_search_feedback().expect("search feedback");
    assert_eq!(feedback.query, "beta");
    assert_eq!(feedback.matches, Some(2));
    assert!(feedback.error.is_none());
    assert_eq!(editor.current_window().cursor().line, 1);
    assert_eq!(editor.cmdline().unwrap().text, "beta");
    // Cancel restores cursor, pattern, and clears search preview.
    editor.handle_key(esc());
    assert_eq!(editor.current_window().cursor(), origin);
    assert_eq!(editor.search_pattern(), None);
    assert!(editor.cmdline_search_feedback().is_none());

    // Submit accepts the match and persists the pattern.
    send(
        &mut editor,
        &[ch('/'), ch('b'), ch('e'), ch('t'), ch('a'), enter()],
    );
    assert_eq!(editor.mode(), Mode::Normal);
    assert_eq!(editor.current_window().cursor().line, 1);
    assert_eq!(editor.search_pattern(), Some("beta"));

    // Disabling incremental preview keeps the cursor until submission.
    let mut ui = UiConfig::default();
    ui.search.incremental = false;
    editor.set_ui_config(ui);
    goto_line(&mut editor, 0);
    let origin = editor.current_window().cursor();
    send(&mut editor, &[ch('/'), ch('a'), ch('l')]);
    assert_eq!(editor.current_window().cursor(), origin);
    editor.handle_key(enter());
    assert_eq!(editor.current_window().cursor().line, 0);
}

#[test]
fn notifications_and_long_messages_preserve_full_text_and_can_dismiss() {
    let dir = TempDir::new("notify");
    let mut editor = Editor::new(Options::default(), dir.path().to_path_buf());
    editor.notify(
        MessageLevel::Info,
        "first line\nsecond line with full long detail",
    );
    editor.notify(MessageLevel::Success, "saved successfully");
    editor.notify(MessageLevel::Warning, "careful");
    editor.notify(
        MessageLevel::Error,
        "E999: impossible error\nwith a continuation line",
    );
    assert_eq!(editor.notifications().count(), 4);
    assert!(editor
        .message_history()
        .entries()
        .any(|entry| entry.text.contains("second line with full long detail")));
    let rendered = editor.message_history().format_for_display();
    assert!(rendered.contains("[SUCCESS] saved successfully"));
    assert!(rendered.contains("with a continuation line"));
    let actions = command(&mut editor, "messages");
    assert!(actions.iter().any(|action| matches!(
        action,
        EditorAction::OpenPager { title, content }
        if title == "Messages" && content.contains("second line with full long detail")
    )));
    assert!(command(&mut editor, "messages clear").is_empty());
    assert!(editor.message_history().is_empty());
    assert!(!editor.has_notifications());

    // Durations expire from the stack but remain in history; persisted errors stay.
    editor.dismiss_notifications();
    editor.notify(MessageLevel::Info, "temporary");
    editor.notify(MessageLevel::Error, "persistent error");
    let now = Instant::now();
    assert!(editor.expire_notifications(now + Duration::from_secs(5)));
    let remaining: Vec<String> = editor.notifications().map(|n| n.text.clone()).collect();
    assert_eq!(remaining, vec!["persistent error"]);
    assert!(editor.message_history().len() >= 2);
    editor.dismiss_notifications();
    assert!(!editor.has_notifications());

    // Disabling notifications still records history.
    let mut ui = UiConfig::default();
    ui.notifications.enabled = false;
    editor.set_ui_config(ui);
    editor.notify(MessageLevel::Info, "history only");
    assert!(!editor.has_notifications());
    assert!(editor
        .message_history()
        .entries()
        .any(|entry| entry.text == "history only"));
}

#[test]
fn open_path_at_and_focus_buffer_at_place_cursor_for_grep_results() {
    let dir = TempDir::new("open-at");
    let first = dir.write("first.txt", "zero\n  one two\nthree four\n");
    let second = dir.write("second.txt", "alpha\nbeta gamma\ndelta\n");
    let mut editor = Editor::new(Options::default(), dir.path().to_path_buf());
    editor.set_view_sizes(&[(editor.active_window_id(), 80, 20)]);
    editor.open_path_at(&first, 1, 4).expect("open at");
    assert_eq!(editor.current_window().cursor().line, 1);
    assert_eq!(editor.current_window().cursor().col, 4);
    assert!(editor
        .current_buffer()
        .display_name()
        .ends_with("first.txt"));

    // Out-of-range locations clamp safely.
    editor.open_path_at(&first, 999, 999).expect("clamped");
    assert_eq!(editor.current_window().cursor().line, 2);
    assert_eq!(editor.current_window().cursor().col, 9);

    // Existing buffer focus with target location uses the same placement.
    let first_id = editor.current_buffer().id();
    editor.open_path(&second).expect("open second");
    let second_id = editor.current_buffer().id();
    assert_ne!(first_id, second_id);
    editor
        .focus_buffer_at(first_id, 0, 2)
        .expect("focus buffer at");
    assert_eq!(editor.current_buffer().id(), first_id);
    assert_eq!(editor.current_window().cursor().line, 0);
    assert_eq!(editor.current_window().cursor().col, 2);
    assert!(editor.focus_buffer_at(999_999, 0, 0).is_err());
}

#[test]
fn floating_terminal_exit_restores_previous_window_focus_and_cleans_up_hidden_exit() {
    let dir = TempDir::new("terminal-focus");
    let file = dir.write("focus.txt", "alpha\nbeta\ngamma\n");
    let mut editor = Editor::new(Options::default(), dir.path().to_path_buf());
    editor.open_files(std::slice::from_ref(&file));
    editor.set_view_sizes(&[(editor.active_window_id(), 80, 20)]);
    // Create two windows and focus the first. Opening/closing/exiting the
    // overlay must restore this exact editor window.
    editor.execute_ex_text("vsplit");
    let first_window = editor.active_window_id();
    editor.handle_key(KeyEvent::ctrl('w'));
    editor.handle_key(KeyEvent::char('w'));
    let focused_window = editor.active_window_id();
    assert_ne!(focused_window, first_window);

    editor.global_terminal_toggle();
    assert_eq!(editor.mode(), Mode::Terminal);
    let terminal_id = editor.floating_terminal().unwrap().terminal_id;
    let buffer_id = editor.floating_terminal().unwrap().buffer_id;

    // Hide preserves process/buffer and restores previous editor focus.
    editor.global_terminal_toggle();
    assert_eq!(editor.mode(), Mode::Normal);
    assert!(editor.floating_terminal().is_none());
    assert!(editor.buffer(buffer_id).is_some());
    assert_eq!(editor.active_window_id(), focused_window);

    // Reopen then exit: panel and buffer disappear, focus and Normal mode return.
    editor.global_terminal_toggle();
    let cleanup = editor.on_terminal_exit(terminal_id, Some(0));
    assert!(cleanup.iter().any(|action| matches!(
        action,
        EditorAction::CloseTerminal(id) if *id == terminal_id
    )));
    assert!(editor.floating_terminal().is_none());
    assert!(editor.buffer(buffer_id).is_none());
    assert_eq!(editor.mode(), Mode::Normal);
    assert_eq!(editor.active_window_id(), focused_window);
    assert!(!editor.has_native_prefix());

    // Reopen creates a fresh instance; exiting while hidden cleans up without
    // hijacking the current editor focus.
    editor.global_terminal_toggle();
    let hidden_exit_id = editor.floating_terminal().unwrap().terminal_id;
    let hidden_exit_buffer = editor.floating_terminal().unwrap().buffer_id;
    editor.global_terminal_toggle(); // hide
    let cleanup = editor.on_terminal_exit(hidden_exit_id, Some(3));
    assert!(cleanup.iter().any(|action| matches!(
        action,
        EditorAction::CloseTerminal(id) if *id == hidden_exit_id
    )));
    assert!(editor.buffer(hidden_exit_buffer).is_none());
    assert_eq!(editor.active_window_id(), focused_window);
    assert!(editor
        .message_history()
        .latest()
        .is_some_and(|msg| msg.text.contains("status 3")));

    // Quit/timeouts aside, reopen after cleanup starts a brand new process.
    editor.global_terminal_toggle();
    assert_ne!(
        editor.floating_terminal().unwrap().terminal_id,
        hidden_exit_id
    );
}

trait KeyCodeExt {
    fn into_key(self) -> KeyEvent;
}

impl KeyCodeExt for KeyCode {
    fn into_key(self) -> KeyEvent {
        KeyEvent::plain(self)
    }
}

fn window_rect(editor: &Editor, width: u16, height: u16) -> (u16, u16, u16, u16) {
    let rect = editor
        .layout(width, height)
        .into_iter()
        .find(|r| r.window == editor.active_window_id())
        .expect("active window must have a rendered rectangle");
    (rect.x, rect.y, rect.width, rect.height)
}

fn press_window_key(editor: &mut Editor, key: char) {
    send(editor, &[ctrl('w'), ch(key)]);
}

#[test]
fn spatial_window_navigation_uses_actual_split_geometry_and_mutations() {
    let dir = TempDir::new("spatial-nav");
    let content: String = (0..60).map(|i| format!("line {i}\n")).collect();
    let mut editor = editor_with_file(&dir, "nav.txt", &content);
    editor.note_screen_size(100, 31); // 100x30 editor area after global statusline.

    // T-shape: top row [left | right], bottom full-width pane.
    command(&mut editor, "split");
    command(&mut editor, "vsplit");
    let top_left_id = editor.active_window_id();
    let (alx, aly, alw, alh) = window_rect(&editor, 100, 30);
    assert_eq!((alx, aly), (0, 0));
    assert!(alw < 100 && alh < 30);

    press_window_key(&mut editor, 'l');
    let top_right_id = editor.active_window_id();
    assert_ne!(top_right_id, top_left_id);
    let (rx, ry, _, rh) = window_rect(&editor, 100, 30);
    assert!(rx >= alx + alw, "Right must land strictly to the right");
    assert_eq!(ry, aly, "top-right keeps the same row span");
    assert_eq!(rh, alh);

    press_window_key(&mut editor, 'h');
    assert_eq!(editor.active_window_id(), top_left_id);
    press_window_key(&mut editor, 'j');
    let bottom_id = editor.active_window_id();
    let (bx, by, bw, bh) = window_rect(&editor, 100, 30);
    assert!(by >= aly + alh, "Down must land strictly below");
    assert_eq!(bx, 0);
    assert_eq!(bw, 100);
    assert!(bh >= 10);

    // No window is left/right of a full-width bottom pane: focus must remain put.
    press_window_key(&mut editor, 'h');
    assert_eq!(editor.active_window_id(), bottom_id);
    press_window_key(&mut editor, 'l');
    assert_eq!(editor.active_window_id(), bottom_id);
    // Up from the bottom with cursor at column 0 chooses the overlapping top-left pane.
    press_window_key(&mut editor, 'k');
    assert_eq!(editor.active_window_id(), top_left_id);

    // Geometry-based full-height left -> split right tie-break follows cursor row.
    command(&mut editor, "only");
    editor.note_screen_size(100, 32);
    command(&mut editor, "vsplit");
    press_window_key(&mut editor, 'l');
    command(&mut editor, "split");
    let top_right = editor.active_window_id();
    press_window_key(&mut editor, 'h');
    let left_id = editor.active_window_id();
    let top_right_rect = editor
        .layout(100, 31)
        .into_iter()
        .find(|r| r.window == top_right)
        .unwrap();
    // Cursor near the top of the full-height left pane selects the top-right pane.
    send(&mut editor, &[ch('g'), ch('g')]);
    press_window_key(&mut editor, 'l');
    assert_eq!(editor.active_window_id(), top_right);
    // Cursor near the bottom selects the bottom-right pane instead of an unrelated pane above.
    press_window_key(&mut editor, 'h');
    assert_eq!(editor.active_window_id(), left_id);
    for _ in 0..25 {
        editor.handle_key(ch('j'));
    }
    press_window_key(&mut editor, 'l');
    let chosen = window_rect(&editor, 100, 31);
    assert_ne!(editor.active_window_id(), top_right);
    assert!(
        chosen.1 > top_right_rect.y,
        "cursor row must pick the aligned lower right pane, got y={} top_y={}",
        chosen.1,
        top_right_rect.y
    );
    // Moving back left from that lower pane must return to the left pane, never above/below.
    press_window_key(&mut editor, 'h');
    let left_now = window_rect(&editor, 100, 31);
    assert_eq!(left_now.0, 0);
    assert_eq!(left_now.2, 50);

    // Resizing changes geometry and navigation still uses the fresh rectangles.
    command(&mut editor, "vertical resize 20");
    let (_, _, lw_after, _) = window_rect(&editor, 100, 31);
    assert_eq!(lw_after, 20, ":vertical resize must be gap-aware");
    press_window_key(&mut editor, 'l');
    command(&mut editor, "resize 8");
    let (_, _, _, lh_after) = window_rect(&editor, 100, 31);
    assert_eq!(lh_after, 8, ":resize must apply to the active pane");

    // Swapping exchanged window position; directional navigation follows the new geometry.
    let before_swap = window_rect(&editor, 100, 31);
    let swapped_id = editor.active_window_id();
    press_window_key(&mut editor, 'x');
    let active_after_swap = editor.active_window_id();
    let after_swap = window_rect(&editor, 100, 31);
    assert_eq!(active_after_swap, swapped_id);
    assert!(
        after_swap.0 != before_swap.0 || after_swap.1 != before_swap.1,
        "Ctrl-W x must move the active window to another geometric slot"
    );
    press_window_key(&mut editor, 'l');
    let moved_right = window_rect(&editor, 100, 31);
    assert_ne!(editor.active_window_id(), active_after_swap);
    assert!(moved_right.0 >= after_swap.0 + after_swap.2);
    press_window_key(&mut editor, 'h');
    let back_left = window_rect(&editor, 100, 31);
    assert!(back_left.0 < moved_right.0);

    // Closing a window mutates the layout; navigation remains directional.
    command(&mut editor, "close");
    let mut layout = editor.layout(100, 31);
    assert_eq!(layout.len(), 2);
    layout.retain(|r| r.window == editor.active_window_id());
    assert_eq!(layout.len(), 1);
    editor.note_screen_size(100, 32);
    for key in ['h', 'l', 'j', 'k'] {
        let before_rect = window_rect(&editor, 100, 31);
        let before_id = editor.active_window_id();
        press_window_key(&mut editor, key);
        if editor.active_window_id() != before_id {
            let after = window_rect(&editor, 100, 31);
            match key {
                'h' => assert!(after.0 < before_rect.0),
                'l' => assert!(after.0 > before_rect.0),
                'k' => assert!(after.1 < before_rect.1),
                'j' => assert!(after.1 > before_rect.1),
                _ => unreachable!(),
            }
        }
    }

    // Narrow viewport still produces non-overlapping geometry and directional moves.
    editor.note_screen_size(24, 8);
    command(&mut editor, "only");
    command(&mut editor, "vsplit");
    command(&mut editor, "split");
    let rects = editor.layout(24, 7);
    assert_eq!(rects.len(), 3);
    for (i, a) in rects.iter().enumerate() {
        assert!(a.x as u32 + a.width as u32 <= 24);
        assert!(a.y as u32 + a.height as u32 <= 7);
        for b in &rects[i + 1..] {
            let overlap_x = a.x < b.x + b.width && b.x < a.x + a.width;
            let overlap_y = a.y < b.y + b.height && b.y < a.y + a.height;
            assert!(!(overlap_x && overlap_y), "narrow panes must not overlap");
        }
    }
    for key in ['h', 'l', 'j', 'k'] {
        let before = window_rect(&editor, 24, 7);
        let id = editor.active_window_id();
        press_window_key(&mut editor, key);
        if editor.active_window_id() != id {
            let after = window_rect(&editor, 24, 7);
            match key {
                'h' => assert!(after.0 < before.0),
                'l' => assert!(after.0 > before.0),
                'k' => assert!(after.1 < before.1),
                'j' => assert!(after.1 > before.1),
                _ => unreachable!(),
            }
        }
    }
}

#[test]
fn terminal_ui_transitions_are_logged_without_user_toasts_but_failures_warn() {
    use lugide_core::NotificationClass;

    let dir = TempDir::new("notif-policy");
    let mut editor = Editor::new(Options::default(), dir.path().to_path_buf());
    editor.set_view_sizes(&[(editor.active_window_id(), 80, 22)]);
    editor.dismiss_notifications();

    // Open, hide, and reopen are visually obvious transitions: no toasts and no
    // user-facing message log noise, while structured diagnostic history stays.
    editor.toggle_floating_terminal();
    editor.dismiss_notifications();
    assert_eq!(editor.notifications().count(), 0);
    let id = editor.floating_terminal().unwrap().terminal_id;
    editor.toggle_floating_terminal(); // hide
    assert_eq!(editor.notifications().count(), 0);
    assert_eq!(editor.message_history().format_for_display(), "No messages");
    assert!(editor.message_history().entries().any(|entry| {
        entry.class == NotificationClass::UiTransition && entry.text.contains("hidden")
    }));
    editor.toggle_floating_terminal(); // reopen existing process
    assert_eq!(editor.notifications().count(), 0);
    assert_eq!(editor.message_history().format_for_display(), "No messages");

    // A normal exit status 0 cleans up silently; a nonzero status is a real
    // warning and remains visible to the user.
    let cleanup = editor.on_terminal_exit(id, Some(0));
    assert!(cleanup
        .iter()
        .any(|action| matches!(action, EditorAction::CloseTerminal(closed) if *closed == id)));
    assert_eq!(editor.notifications().count(), 0);
    assert_eq!(editor.message_history().format_for_display(), "No messages");
    assert!(editor.message_history().entries().any(|entry| {
        entry.class == NotificationClass::UiTransition && entry.text.contains("status 0")
    }));

    editor.toggle_floating_terminal();
    let next_id = editor.floating_terminal().unwrap().terminal_id;
    editor.dismiss_notifications();
    let cleanup = editor.on_terminal_exit(next_id, Some(2));
    assert!(matches!(
        cleanup.as_slice(),
        [EditorAction::CloseTerminal(_)]
    ));
    let toasts: Vec<_> = editor.notifications().collect();
    assert_eq!(toasts.len(), 1);
    assert_eq!(toasts[0].level, MessageLevel::Warning);
    assert_eq!(toasts[0].class, NotificationClass::UserFacing);
    assert!(toasts[0].text.contains("status 2"));
    assert!(editor
        .message_history()
        .format_for_display()
        .contains("status 2"));

    // Closing and no-op close transitions stay silent; a real spawn failure is
    // reported by the caller without a bogus "exited" toast.
    editor.toggle_floating_terminal();
    editor.dismiss_notifications();
    let history_before_close = editor.message_history().format_for_display();
    let close_actions = editor.close_floating_terminal(false);
    assert_eq!(close_actions.len(), 1);
    assert_eq!(editor.notifications().count(), 0);
    let history_after_close = editor.message_history().format_for_display();
    assert!(
        !history_after_close.contains("Floating terminal closed"),
        "UI close transition must not pollute user-facing :messages history"
    );
    assert!(!history_after_close.contains("No floating terminal open"));
    editor.close_floating_terminal(false); // nothing open
    assert_eq!(editor.notifications().count(), 0);
    assert_eq!(
        editor.message_history().format_for_display(),
        history_after_close
    );
    assert!(editor.message_history().entries().any(|entry| {
        entry.class == NotificationClass::UiTransition
            && entry.text.contains("Floating terminal closed")
    }));
    let _ = history_before_close;
}

#[test]
fn escape_cancels_all_pending_native_sequences_without_errors_or_stale_state() {
    let dir = TempDir::new("esc-cancel");
    let mut editor = editor_with_file(&dir, "esc.txt", "alpha beta\ngamma delta\n");
    editor.dismiss_notifications();

    let assert_clean = |editor: &mut Editor, label: &str| {
        assert!(
            !editor.has_active_native_sequence(),
            "{label}: native sequence state must be cleared after Esc"
        );
        assert!(
            editor.input_count_for_test().is_none(),
            "{label}: count cleared"
        );
        assert_eq!(
            editor.mode(),
            Mode::Normal,
            "{label}: Esc cancellation must restore Normal mode when appropriate"
        );
        let error_toasts: Vec<String> = editor
            .notifications()
            .filter(|n| n.level == MessageLevel::Error)
            .map(|n| n.text.clone())
            .collect();
        assert!(
            error_toasts.is_empty(),
            "{label}: Esc must not emit errors: {error_toasts:?}"
        );
        editor.dismiss_notifications();
    };

    // Every Normal native prefix depth cancels cleanly and completely.
    for (label, keys) in [
        ("count", vec![ch('3')]),
        ("register", vec![ch('"')]),
        ("macro-record", vec![ch('q')]),
        ("macro-replay", vec![ch('@')]),
        ("find-char", vec![ch('f')]),
        ("replace-char", vec![ch('r')]),
        ("g-prefix", vec![ch('g')]),
        ("z-prefix", vec![ch('z')]),
        ("window-prefix", vec![ctrl('w')]),
        ("operator", vec![ch('d')]),
        ("operator-text-object", vec![ch('d'), ch('i')]),
        ("operator-find", vec![ch('d'), ch('f')]),
        ("operator-g", vec![ch('d'), ch('g')]),
    ] {
        send(&mut editor, &keys);
        editor.handle_key(esc());
        assert_clean(&mut editor, label);
        // The next key is processed normally from a fresh state.
        editor.handle_key(ch('h'));
        assert_eq!(editor.mode(), Mode::Normal);
    }
    assert_eq!(editor.current_buffer().text(), "alpha beta\ngamma delta");

    // Insert register pending: first Esc cancels only the pending prompt, the
    // next Esc exits Insert mode normally.
    editor.handle_key(ch('i'));
    editor.handle_key(ctrl('r'));
    assert!(editor.has_active_native_sequence());
    editor.handle_key(esc());
    assert_eq!(editor.mode(), Mode::Insert);
    assert!(!editor.has_active_native_sequence());
    editor.handle_key(esc());
    assert_eq!(editor.mode(), Mode::Normal);
    editor.dismiss_notifications();
    assert!(!editor
        .notifications()
        .any(|n| n.level == MessageLevel::Error));

    // Visual pending text object / find: Esc cancels pending interaction while
    // remaining in Visual; next Esc exits Visual normally.
    editor.handle_key(ch('v'));
    editor.handle_key(ch('i'));
    assert!(editor.has_active_native_sequence());
    editor.handle_key(esc());
    assert!(matches!(editor.mode(), Mode::Visual(_)));
    assert!(!editor.has_active_native_sequence());
    editor.handle_key(esc());
    assert_eq!(editor.mode(), Mode::Normal);

    // Command-line and search prompts cancel without errors and leave Normal.
    editor.handle_key(ch(':'));
    editor.handle_key(ch('a'));
    editor.handle_key(esc());
    assert_eq!(editor.mode(), Mode::Normal);
    editor.handle_key(ch('/'));
    editor.handle_key(ch('x'));
    editor.handle_key(esc());
    assert_eq!(editor.mode(), Mode::Normal);
    assert!(editor
        .notifications()
        .all(|n| n.level != MessageLevel::Error));

    // Clean Normal Esc remains a no-op with no error.
    editor.handle_key(esc());
    assert_eq!(editor.mode(), Mode::Normal);
    assert!(!editor.has_active_native_sequence());
}

#[test]
fn folding_state_stays_collapsed_across_scroll_resize_focus_edits_and_undo_redo() {
    let dir = TempDir::new("fold-stability");
    let source = "let pre = 0;\nfn a() {\n    let x = 1;\n    let y = 2;\n}\nlet mid = 1;\nfn b() {\n    if true {\n        let inner = 1;\n    }\n    let tail = 2;\n}\nlet end = 3;\n";
    let mut editor = editor_with_file(&dir, "folds.rs", source);
    let wid = editor.active_window_id();
    editor.set_view_sizes(&[(wid, 60, 12)]);
    assert_eq!(editor.current_buffer().language().name(), "rust");

    // Close outer function folds and a nested if fold.
    goto_line_absolute(&mut editor, 1);
    send(&mut editor, &[ch('z'), ch('c')]);
    assert!(editor.current_buffer().closed_fold_at(1).is_some());
    goto_line_absolute(&mut editor, 6);
    send(&mut editor, &[ch('z'), ch('c')]);
    assert!(editor.current_buffer().closed_fold_at(6).is_some());
    // Open the outer fold briefly to close the nested inner fold, then close
    // the outer fold again: both identities remain independently recorded.
    send(&mut editor, &[ch('z'), ch('o')]);
    goto_line_absolute(&mut editor, 7);
    send(&mut editor, &[ch('z'), ch('c')]);
    assert!(editor.current_buffer().closed_fold_at(7).is_some());
    goto_line_absolute(&mut editor, 6);
    send(&mut editor, &[ch('z'), ch('c')]);
    assert!(editor.current_buffer().closed_fold_at(6).is_some());
    let summary = editor
        .current_buffer()
        .fold_summary(editor.current_buffer().closed_fold_at(1).unwrap());
    assert!(summary.contains("fn a"), "fold summary: {summary:?}");

    let assert_folded = |editor: &Editor, label: &str| {
        let buf = editor.current_buffer();
        assert!(
            buf.closed_fold_at(1).is_some(),
            "{label}: fn a must stay folded"
        );
        assert!(
            buf.closed_fold_at(6).is_some(),
            "{label}: fn b must stay folded"
        );
        assert!(
            buf.closed_fold_at(7).is_some(),
            "{label}: nested if must stay folded"
        );
    };
    let assert_top_visible = |editor: &Editor, label: &str| {
        let buf = editor.current_buffer();
        let top = editor.current_window().top_line();
        if let Some(fold) = buf.closed_fold_covering(top) {
            assert_eq!(
                top, fold.start_line,
                "{label}: top_line {top} must not render a hidden fold body"
            );
        }
    };

    // Scrolling down/up through folds never mutates fold state and never leaves
    // the viewport anchored inside a hidden fold body.
    for _ in 0..25 {
        editor.handle_key(ch('j'));
        assert_folded(&editor, "scroll down");
        assert_top_visible(&editor, "scroll down");
    }
    send(&mut editor, &[ctrl('d')]);
    assert_folded(&editor, "half-page down");
    assert_top_visible(&editor, "half-page down");
    for _ in 0..20 {
        editor.handle_key(ch('k'));
        assert_folded(&editor, "scroll up");
        assert_top_visible(&editor, "scroll up");
    }
    send(&mut editor, &[ctrl('u')]);
    assert_folded(&editor, "half-page up");
    send(&mut editor, &[ch('z'), ch('b')]);
    assert_folded(&editor, "zb");
    assert_top_visible(&editor, "zb");
    send(&mut editor, &[ch('z'), ch('t')]);
    assert_folded(&editor, "zt");
    assert_top_visible(&editor, "zt");
    send(&mut editor, &[ch('z'), ch('z')]);
    assert_folded(&editor, "zz");
    assert_top_visible(&editor, "zz");

    // Terminal resize preserves folds.
    editor.set_view_sizes(&[(wid, 60, 7)]);
    assert_folded(&editor, "resize small");
    assert_top_visible(&editor, "resize small");
    editor.set_view_sizes(&[(wid, 100, 24)]);
    assert_folded(&editor, "resize large");
    assert_top_visible(&editor, "resize large");

    // Focus changes between split windows displaying the same buffer preserve folds.
    command(&mut editor, "vsplit");
    assert_folded(&editor, "vsplit focus new window");
    press_window_key(&mut editor, 'l');
    assert_folded(&editor, "focus sibling window");
    press_window_key(&mut editor, 'h');
    command(&mut editor, "only");
    assert_folded(&editor, "only window");

    // Editing above a folded region shifts fold identities with the lines.
    goto_line_absolute(&mut editor, 0);
    editor.handle_key(ch('o'));
    type_text(&mut editor, "let inserted = 1;");
    editor.handle_key(esc());
    assert!(editor.current_buffer().closed_fold_at(2).is_some());
    assert!(editor.current_buffer().closed_fold_at(7).is_some());
    assert!(editor.current_buffer().closed_fold_at(8).is_some());

    // Undo/redo preserve the remapped/restored closed folds.
    editor.handle_key(ch('u'));
    assert_folded(&editor, "after undo above edit");
    editor.handle_key(ctrl('r'));
    assert!(editor.current_buffer().closed_fold_at(2).is_some());
    assert!(editor.current_buffer().closed_fold_at(7).is_some());
    assert!(editor.current_buffer().closed_fold_at(8).is_some());

    // Editing below folded regions keeps them closed; expanding/reopening outer
    // reveals the independently closed inner fold, and collapse/expand repeats.
    goto_line_absolute(&mut editor, 20);
    editor.handle_key(ch('o'));
    type_text(&mut editor, "let below = 1;");
    editor.handle_key(esc());
    assert!(editor.current_buffer().closed_fold_at(2).is_some());
    assert!(editor.current_buffer().closed_fold_at(7).is_some());
    assert!(editor.current_buffer().closed_fold_at(8).is_some());
    goto_line_absolute(&mut editor, 7);
    send(&mut editor, &[ch('z'), ch('o')]);
    assert!(editor.current_buffer().closed_fold_at(7).is_none());
    assert!(editor.current_buffer().closed_fold_at(8).is_some());
    goto_line_absolute(&mut editor, 7);
    send(&mut editor, &[ch('z'), ch('c')]);
    assert!(editor.current_buffer().closed_fold_at(7).is_some());
    send(&mut editor, &[ch('z'), ch('R')]);
    assert!(editor.current_buffer().closed_fold_at(2).is_none());
    assert!(editor.current_buffer().closed_fold_at(7).is_none());
    assert!(editor.current_buffer().closed_fold_at(8).is_none());
}

#[test]
fn shift_hjkl_and_shift_arrows_jump_with_config_folds_visual_and_safe_insert_text() {
    let dir = TempDir::new("shift-jump");
    let lines: String = (0..30)
        .map(|i| format!("line {i:02} abcdefghij\n"))
        .collect();
    let mut editor = editor_with_file(&dir, "jump.txt", &lines);
    let wid = editor.active_window_id();
    editor.set_view_sizes(&[(wid, 50, 20)]);
    command(&mut editor, "set jumpstep=3");

    // Uppercase letters jump by the configured step in Normal mode.
    send(&mut editor, &[ch('g'), ch('g')]);
    editor.handle_key(ch('J'));
    assert_eq!(editor.current_window().cursor().line, 3);
    let shift_down = KeyEvent {
        code: KeyCode::Down,
        modifiers: lugide_input::Modifiers {
            ctrl: false,
            alt: false,
            shift: true,
        },
    };
    let shift_up = KeyEvent {
        code: KeyCode::Up,
        modifiers: lugide_input::Modifiers {
            ctrl: false,
            alt: false,
            shift: true,
        },
    };
    let shift_right = KeyEvent {
        code: KeyCode::Right,
        modifiers: lugide_input::Modifiers {
            ctrl: false,
            alt: false,
            shift: true,
        },
    };
    let shift_left = KeyEvent {
        code: KeyCode::Left,
        modifiers: lugide_input::Modifiers {
            ctrl: false,
            alt: false,
            shift: true,
        },
    };
    editor.handle_key(shift_down);
    assert_eq!(editor.current_window().cursor().line, 6);
    editor.handle_key(shift_up);
    assert_eq!(editor.current_window().cursor().line, 3);
    editor.handle_key(ch('K'));
    assert_eq!(editor.current_window().cursor().line, 0);
    editor.handle_key(ch('K'));
    assert_eq!(
        editor.current_window().cursor().line,
        0,
        "up jump clamps at boundary"
    );
    editor.handle_key(ch('L'));
    assert_eq!(editor.current_window().cursor().col, 3);
    editor.handle_key(shift_right);
    assert_eq!(editor.current_window().cursor().col, 6);
    editor.handle_key(shift_left);
    assert_eq!(editor.current_window().cursor().col, 3);
    editor.handle_key(ch('H'));
    assert_eq!(
        editor.current_window().cursor().col,
        0,
        "left jump clamps at boundary"
    );
    // Counts scale jump distance.
    send(&mut editor, &[ch('2'), ch('J')]);
    assert_eq!(editor.current_window().cursor().line, 6);

    // Shift movement skips closed folds and respects document boundaries.
    let fold_source = "fn f() {\n    let a = 1;\n    let b = 2;\n    let c = 3;\n}\nafter1\nafter2\nafter3\nafter4\n";
    let mut folded = editor_with_file(&dir, "jump.rs", fold_source);
    folded.set_view_sizes(&[(folded.active_window_id(), 50, 15)]);
    command(&mut folded, "set jumpstep=3");
    send(&mut folded, &[ch('g'), ch('g')]);
    send(&mut folded, &[ch('z'), ch('c')]);
    assert!(folded.current_buffer().closed_fold_at(0).is_some());
    folded.handle_key(ch('J'));
    assert!(
        !folded
            .current_buffer()
            .closed_fold_covering(folded.current_window().cursor().line)
            .is_some_and(|fold| folded.current_window().cursor().line > fold.start_line),
        "jump must not land in hidden fold body"
    );
    assert_eq!(folded.current_window().cursor().line, 7);
    folded.handle_key(ch('K'));
    assert_eq!(folded.current_window().cursor().line, 0);

    // Visual mode conserves the anchor and extends selection with jump movement.
    send(&mut editor, &[ch('g'), ch('g')]);
    editor.handle_key(ch('v'));
    let anchor_before = editor.visual_selection().unwrap().anchor;
    editor.handle_key(ch('J'));
    editor.handle_key(shift_right);
    let selection = editor
        .visual_selection()
        .expect("visual selection preserved");
    assert_eq!(selection.anchor, anchor_before);
    assert_eq!(selection.cursor.line, 3);
    assert_eq!(selection.cursor.col, 3);
    editor.handle_key(esc());
    assert!(editor.visual_selection().is_none());
    assert_eq!(editor.mode(), Mode::Normal);

    // Uppercase text entry in Insert mode is completely unaffected.
    send(&mut editor, &[ch('g'), ch('g')]);
    editor.handle_key(ch('i'));
    type_text(&mut editor, "HJKL");
    assert_eq!(editor.mode(), Mode::Insert);
    assert!(editor.current_buffer().line(0).unwrap().starts_with("HJKL"));
    editor.handle_key(esc());
    assert_eq!(editor.mode(), Mode::Normal);
}

#[test]
fn scrolloff_and_sidescrolloff_keep_comfortable_context_across_moves_folds_wrap_resize_and_splits()
{
    let dir = TempDir::new("scrolloff");
    let lines: String = (0..80)
        .map(|i| format!("line {i:03} abcdefghij\n"))
        .collect();
    let mut editor = editor_with_file(&dir, "scroll.txt", &lines);
    let wid = editor.active_window_id();
    editor.set_view_sizes(&[(wid, 50, 20)]);
    assert_eq!(editor.effective_options(wid).scrolloff, 5);

    // Moving down scrolls before the cursor reaches the bottom edge.
    for _ in 0..10 {
        editor.handle_key(ch('j'));
    }
    assert_eq!(editor.current_window().cursor().line, 10);
    assert_eq!(editor.current_window().top_line(), 0);
    for _ in 0..5 {
        editor.handle_key(ch('j'));
    }
    let cursor_line = editor.current_window().cursor().line;
    let top = editor.current_window().top_line();
    let row = cursor_line.saturating_sub(top);
    assert_eq!(cursor_line, 15);
    assert!(
        (5..=14).contains(&row),
        "cursor row {row} must keep scrolloff margins"
    );
    assert!(top >= 1);
    // Moving back up scrolls only when the top margin is threatened.
    for _ in 0..10 {
        editor.handle_key(ch('k'));
    }
    let row = editor.current_window().cursor().line - editor.current_window().top_line();
    assert!(row >= 5, "upward movement preserves top context row={row}");

    // Configurable scrolloff and safe clamping on short viewports.
    command(&mut editor, "set scrolloff=2");
    editor.set_view_sizes(&[(wid, 50, 5)]);
    assert_eq!(editor.effective_options(wid).scrolloff, 2);
    send(&mut editor, &[ch('g'), ch('g')]);
    for _ in 0..8 {
        editor.handle_key(ch('j'));
    }
    let cursor = editor.current_window().cursor().line;
    let top = editor.current_window().top_line();
    assert!(cursor >= top && cursor < top + 5);

    // Horizontal margin keeps columns of context on long nowrap lines.
    command(&mut editor, "set nowrap sidescrolloff=2");
    editor.set_view_sizes(&[(wid, 16, 12)]);
    for _ in 0..25 {
        editor.handle_key(ch('l'));
    }
    let win = editor.current_window().clone();
    let left = win.left_col();
    assert!(
        left > 0,
        "horizontal scrolling must engage with sidescrolloff"
    );
    assert!(
        win.cursor().col >= left + 2,
        "cursor col {} must keep sidescrolloff from left {}",
        win.cursor().col,
        left
    );

    // Multiple splits maintain independent scroll margins and keep folds closed.
    let fold_source =
        "fn outer() {\n    let a = 1;\n    let b = 2;\n    let c = 3;\n    let d = 4;\n}\n"
            .to_string()
            + &(0..40).map(|i| format!("after {i}\n")).collect::<String>();
    let mut folded = editor_with_file(&dir, "scroll.rs", &fold_source);
    command(&mut folded, "split");
    let top_wid = folded.active_window_id();
    press_window_key(&mut folded, 'j');
    let bottom_wid = folded.active_window_id();
    folded.set_view_sizes(&[(top_wid, 50, 8), (bottom_wid, 50, 18)]);
    command(&mut folded, "set scrolloff=4");
    send(&mut folded, &[ch('g'), ch('g')]);
    send(&mut folded, &[ch('z'), ch('c')]);
    assert!(folded.current_buffer().closed_fold_at(0).is_some());
    for _ in 0..25 {
        folded.handle_key(ch('j'));
    }
    let bottom_cursor = folded.current_window().cursor().line;
    let bottom_top = folded.current_window().top_line();
    assert!(bottom_cursor >= bottom_top && bottom_cursor < bottom_top + 18);
    assert!(folded.current_buffer().closed_fold_at(0).is_some());
    assert!(folded
        .current_buffer()
        .closed_fold_covering(bottom_top)
        .is_none_or(|fold| bottom_top == fold.start_line));
    press_window_key(&mut folded, 'k');
    folded.set_view_sizes(&[(top_wid, 50, 8)]);
    let top_cursor = folded.current_window().cursor().line;
    let top_top = folded.current_window().top_line();
    assert!(top_cursor >= top_top && top_cursor < top_top + 8);

    // Wrapped lines count visual rows and keep the cursor inside the viewport.
    let long_lines: String = (0..30)
        .map(|i| format!("`{i:02}` {}\n", "abcdefghij".repeat(12)))
        .collect();
    let mut wrapped = editor_with_file(&dir, "wrap.txt", &long_lines);
    let wwid = wrapped.active_window_id();
    wrapped.set_view_sizes(&[(wwid, 24, 9)]);
    command(&mut wrapped, "set scrolloff=2 wrap");
    for _ in 0..12 {
        wrapped.handle_key(ch('j'));
    }
    let cursor = wrapped.current_window().cursor().line;
    let top = wrapped.current_window().top_line();
    assert!(cursor >= top, "wrapped cursor must be at/below view top");
    assert!(top > 0, "wrapped scrolling should advance view top");
}
