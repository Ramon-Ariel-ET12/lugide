use lugide_config::Options;
use lugide_core::{Editor, EditorAction, MessageLevel, Mode};
use lugide_input::{KeyCode, KeyEvent};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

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
        .status_message()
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
        .status_message()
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
