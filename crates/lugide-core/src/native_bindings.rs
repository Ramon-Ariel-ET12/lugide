//! Authoritative native binding catalogue registered through the public
//! mapping registration API. Which-Key never maintains a parallel list: all
//! root and pending native hints are derived from these registered descriptors
//! and prompt hints, filtered by typed runtime context.

use lugide_input::{
    parse_key_notation, KeyEvent, MapMode, MappingBufferType, MappingContext, MappingEngine,
    MappingSurface,
};

struct NativeRootBinding {
    mode: MapMode,
    key: &'static str,
    description: &'static str,
    group: bool,
}

const NORMAL_NATIVE_ROOT: &[NativeRootBinding] = &[
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "<C-w>",
        description: "Window management",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "g",
        description: "g motions",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "z",
        description: "Viewport and folds",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "d",
        description: "Delete operator",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "c",
        description: "Change operator",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "y",
        description: "Yank operator",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "\"",
        description: "Register prefix",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "f",
        description: "Find character forward",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "F",
        description: "Find character backward",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "t",
        description: "Till character forward",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "T",
        description: "Till character backward",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "r",
        description: "Replace character",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "q",
        description: "Record macro",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "@",
        description: "Replay macro",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "v",
        description: "Enter Visual mode",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "V",
        description: "Enter Visual line mode",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "<C-v>",
        description: "Enter Visual block mode",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "i",
        description: "Insert before cursor",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "I",
        description: "Insert at first non-blank",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "a",
        description: "Insert after cursor",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "A",
        description: "Insert at line end",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "o",
        description: "Open line below",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "O",
        description: "Open line above",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "R",
        description: "Replace mode",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "x",
        description: "Delete character",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "X",
        description: "Delete character before",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "s",
        description: "Substitute character",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "p",
        description: "Paste after",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "P",
        description: "Paste before",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "u",
        description: "Undo",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "<C-r>",
        description: "Redo",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: ":",
        description: "Command line",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "/",
        description: "Search forward",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "?",
        description: "Search backward",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "n",
        description: "Repeat search",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "N",
        description: "Repeat search backward",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "*",
        description: "Search word forward",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "#",
        description: "Search word backward",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: ".",
        description: "Repeat last change",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "J",
        description: "Jump down",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Normal,
        key: "Y",
        description: "Yank to end of line",
        group: false,
    },
];

const VISUAL_NATIVE_ROOT: &[NativeRootBinding] = &[
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "g",
        description: "g motions",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "\"",
        description: "Register prefix",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "f",
        description: "Find character forward",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "F",
        description: "Find character backward",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "t",
        description: "Till character forward",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "T",
        description: "Till character backward",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "i",
        description: "Inside text object",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "a",
        description: "Around text object",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "r",
        description: "Replace character",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "z",
        description: "Center cursor",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "v",
        description: "Visual character mode",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "V",
        description: "Visual line mode",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "<C-v>",
        description: "Visual block mode",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "o",
        description: "Swap selection end",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "O",
        description: "Swap block corner",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "d",
        description: "Delete selection",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "x",
        description: "Delete selection",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "c",
        description: "Change selection",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "s",
        description: "Change selection",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "y",
        description: "Yank selection",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "p",
        description: "Paste over selection",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "P",
        description: "Paste before selection",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: "~",
        description: "Toggle case",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Visual,
        key: ":",
        description: "Command line for selection",
        group: false,
    },
];

const INSERT_NATIVE_ROOT: &[NativeRootBinding] = &[
    NativeRootBinding {
        mode: MapMode::Insert,
        key: "<C-r>",
        description: "Insert register",
        group: true,
    },
    NativeRootBinding {
        mode: MapMode::Insert,
        key: "<C-w>",
        description: "Delete word backward",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Insert,
        key: "<C-u>",
        description: "Delete to line start",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Insert,
        key: "<C-h>",
        description: "Move left",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Insert,
        key: "<C-j>",
        description: "Move down",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Insert,
        key: "<C-k>",
        description: "Move up",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Insert,
        key: "<C-c>",
        description: "Exit insert mode",
        group: false,
    },
    NativeRootBinding {
        mode: MapMode::Insert,
        key: "<C-[>",
        description: "Exit insert mode",
        group: false,
    },
];

fn text_context() -> MappingContext {
    MappingContext::default()
        .with_buffer_type(MappingBufferType::Text)
        .with_surface(MappingSurface::Editor)
}

fn explorer_context() -> MappingContext {
    MappingContext::default()
        .with_buffer_type(MappingBufferType::Directory)
        .with_surface(MappingSurface::Explorer)
}

fn terminal_context() -> MappingContext {
    MappingContext::default()
        .with_buffer_type(MappingBufferType::Terminal)
        .with_surface(MappingSurface::Terminal)
}

fn keys(spec: &str) -> Vec<KeyEvent> {
    parse_key_notation(spec, None).unwrap_or_default()
}

fn single_key(spec: &str) -> Option<KeyEvent> {
    let parsed = match spec {
        "Left" | "Right" | "Up" | "Down" => parse_key_notation(&format!("<{spec}>"), None)
            .ok()?
            .into_iter()
            .next()?,
        "<" => KeyEvent::char('<'),
        ">" => KeyEvent::char('>'),
        _ => parse_key_notation(spec, None)
            .ok()
            .and_then(|keys| keys.into_iter().next())
            .unwrap_or_else(|| KeyEvent::char(spec.chars().next().unwrap_or('?'))),
    };
    Some(parsed)
}

fn register_native(
    engine: &mut MappingEngine,
    mode: MapMode,
    lhs_spec: &str,
    description: &str,
    group: bool,
    context: MappingContext,
) {
    let lhs = keys(lhs_spec);
    if lhs.is_empty() {
        return;
    }
    let _ = engine.set_native_mapping(mode, lhs, description, group, context);
}

fn register_pair(
    engine: &mut MappingEngine,
    mode: MapMode,
    prefix: &str,
    key_spec: &str,
    description: &str,
    group: bool,
    context: MappingContext,
) {
    let mut lhs = keys(prefix);
    let Some(key) = single_key(key_spec) else {
        return;
    };
    lhs.push(key);
    let _ = engine.set_native_mapping(mode, lhs, description, group, context);
}

fn register_prompt(
    engine: &mut MappingEngine,
    mode: MapMode,
    prefix: &str,
    key: &str,
    description: &str,
    context: MappingContext,
) {
    let prefix_keys = keys(prefix);
    if prefix_keys.is_empty() {
        return;
    }
    engine.set_native_prompt(mode, prefix_keys, key, description, context);
}

/// Register the complete native editor binding catalogue into the effective
/// mapping registry. Called whenever a `MappingEngine` is built or rebuilt.
pub fn register_native_bindings(engine: &mut MappingEngine) {
    let editor_context = text_context();
    for table in [NORMAL_NATIVE_ROOT, VISUAL_NATIVE_ROOT, INSERT_NATIVE_ROOT] {
        for binding in table {
            // The global terminal toggle is registered as a builtin across all
            // modes by the application; skip the duplicate fallback entry.
            if binding.key == "<C-\\>" {
                continue;
            }
            register_native(
                engine,
                binding.mode,
                binding.key,
                binding.description,
                binding.group,
                editor_context.clone(),
            );
        }
    }

    // Global terminal toggle across every mapping mode/surface context.
    for mode in [
        MapMode::Normal,
        MapMode::Visual,
        MapMode::Insert,
        MapMode::Cmdline,
        MapMode::Terminal,
    ] {
        register_native(
            engine,
            mode,
            "<C-\\>",
            "Toggle floating terminal",
            false,
            MappingContext::default(),
        );
    }
    for (mode, key, description) in [
        (MapMode::Normal, "H", "Jump left"),
        (MapMode::Normal, "J", "Jump down"),
        (MapMode::Normal, "K", "Jump up"),
        (MapMode::Normal, "L", "Jump right"),
        (MapMode::Visual, "H", "Jump left"),
        (MapMode::Visual, "J", "Jump down"),
        (MapMode::Visual, "K", "Jump up"),
        (MapMode::Visual, "L", "Jump right"),
    ] {
        register_native(
            engine,
            mode,
            key,
            description,
            false,
            editor_context.clone(),
        );
    }
    register_explorer_bindings(engine);
    register_terminal_bindings(engine);
    register_prefix_bindings(engine, &editor_context);
    register_prompt_hints(engine, &editor_context);
}

fn register_explorer_bindings(engine: &mut MappingEngine) {
    let context = explorer_context();
    for (key, description) in [
        ("h", "Go to parent directory"),
        ("l", "Open selected entry"),
        ("<Enter>", "Open selected entry"),
        ("j", "Move down"),
        ("k", "Move up"),
        ("G", "Go to last entry"),
        ("a", "Create new entry"),
        ("d", "Delete selected entry"),
        ("r", "Rename selected entry"),
        ("C", "Copy selected entry"),
        ("R", "Reload directory"),
        (".", "Toggle hidden files"),
        ("q", "Close directory buffer"),
    ] {
        register_native(
            engine,
            MapMode::Normal,
            key,
            description,
            false,
            context.clone(),
        );
    }
    register_native(
        engine,
        MapMode::Normal,
        "g",
        "Directory navigation",
        true,
        context.clone(),
    );
    register_pair(
        engine,
        MapMode::Normal,
        "g",
        "g",
        "Go to first entry",
        false,
        context.clone(),
    );
}

fn register_terminal_bindings(engine: &mut MappingEngine) {
    let context = terminal_context();
    for (key, description) in [
        ("j", "Scroll down"),
        ("k", "Scroll up"),
        ("G", "Scroll to bottom"),
        ("i", "Enter terminal mode"),
        ("<Enter>", "Enter terminal mode"),
        (":", "Command line"),
        ("<C-d>", "Scroll down half page"),
        ("<C-u>", "Scroll up half page"),
    ] {
        register_native(
            engine,
            MapMode::Normal,
            key,
            description,
            false,
            context.clone(),
        );
    }
}

fn register_prefix_bindings(engine: &mut MappingEngine, context: &MappingContext) {
    // Window management prefix.
    let window_entries: &[(&str, &str)] = &[
        ("w", "Next window"),
        ("p", "Previous window"),
        ("h", "Focus left"),
        ("j", "Focus down"),
        ("k", "Focus up"),
        ("l", "Focus right"),
        ("c", "Close window"),
        ("q", "Close window"),
        ("o", "Close other windows"),
        ("s", "Split horizontally"),
        ("v", "Split vertically"),
        ("+", "Increase height"),
        ("-", "Decrease height"),
        (">", "Increase width"),
        ("<", "Decrease width"),
        ("=", "Equalize windows"),
        ("x", "Swap with next window"),
        ("Left", "Focus left"),
        ("Right", "Focus right"),
        ("Up", "Focus up"),
        ("Down", "Focus down"),
    ];
    for (key, description) in window_entries {
        register_pair(
            engine,
            MapMode::Normal,
            "<C-w>",
            key,
            description,
            false,
            context.clone(),
        );
    }

    // g motion prefix (normal + visual).
    for (key, description) in [
        ("g", "Go to first line / count"),
        ("J", "Join lines without space"),
        ("<C-j>", "Join lines with space"),
        ("j", "Move down visual row"),
        ("k", "Move up visual row"),
    ] {
        register_pair(
            engine,
            MapMode::Normal,
            "g",
            key,
            description,
            false,
            context.clone(),
        );
    }
    for (key, description) in [
        ("H", "Screen top"),
        ("M", "Screen middle"),
        ("L", "Screen bottom"),
    ] {
        register_pair(
            engine,
            MapMode::Normal,
            "g",
            key,
            description,
            false,
            context.clone(),
        );
    }
    register_pair(
        engine,
        MapMode::Visual,
        "g",
        "g",
        "Go to first line / count",
        false,
        context.clone(),
    );

    // Viewport / fold prefix.
    for (key, description) in [
        ("z", "Center cursor"),
        ("t", "Scroll cursor to top"),
        ("b", "Scroll cursor to bottom"),
    ] {
        register_pair(
            engine,
            MapMode::Normal,
            "z",
            key,
            description,
            false,
            context.clone(),
        );
    }
    let fold_context = context.clone().with_fold_enabled(true);
    for (key, description) in [
        ("a", "Toggle fold"),
        ("o", "Open fold"),
        ("c", "Close fold"),
        ("R", "Open all folds"),
        ("M", "Close all folds"),
        ("j", "Next fold"),
        ("k", "Previous fold"),
    ] {
        register_pair(
            engine,
            MapMode::Normal,
            "z",
            key,
            description,
            false,
            fold_context.clone(),
        );
    }

    // Operator pending motions, text objects, and doubled operators.
    let motions: &[(&str, &str)] = &[
        ("w", "Word forward"),
        ("W", "WORD forward"),
        ("b", "Word backward"),
        ("B", "WORD backward"),
        ("e", "Word end"),
        ("E", "WORD end"),
        ("0", "Line start"),
        ("^", "First non-blank"),
        ("$", "Line end"),
        ("h", "Character left"),
        ("j", "Line down"),
        ("k", "Line up"),
        ("l", "Character right"),
        ("G", "Go to line"),
        ("H", "Screen top"),
        ("M", "Screen middle"),
        ("L", "Screen bottom"),
        ("{", "Paragraph backward"),
        ("}", "Paragraph forward"),
        (";", "Repeat find"),
        (",", "Repeat find reversed"),
    ];
    let text_objects: &[(&str, &str)] = &[
        ("w", "Word"),
        ("\"", "Double-quoted string"),
        ("'", "Single-quoted string"),
        ("`", "Backtick string"),
        ("(", "Parentheses"),
        (")", "Parentheses"),
        ("b", "Parentheses"),
        ("[", "Brackets"),
        ("]", "Brackets"),
        ("{", "Braces"),
        ("}", "Braces"),
        ("B", "Braces"),
        ("<", "Angle brackets"),
        (">", "Angle brackets"),
    ];
    for (op_spec, op_char, line_desc) in [
        ("d", 'd', "Delete line"),
        ("c", 'c', "Change line"),
        ("y", 'y', "Yank line"),
    ] {
        let _ = op_char;
        register_native(
            engine,
            MapMode::Normal,
            &format!("{op_spec}{op_spec}"),
            line_desc,
            false,
            context.clone(),
        );
        for (key, description) in motions {
            register_pair(
                engine,
                MapMode::Normal,
                op_spec,
                key,
                description,
                false,
                context.clone(),
            );
        }
        for (prefix_key, group_desc) in [
            ("f", "Find character forward"),
            ("F", "Find character backward"),
            ("t", "Till character forward"),
            ("T", "Till character backward"),
            ("i", "Inside text object"),
            ("a", "Around text object"),
            ("g", "g motions"),
        ] {
            register_pair(
                engine,
                MapMode::Normal,
                op_spec,
                prefix_key,
                group_desc,
                true,
                context.clone(),
            );
        }
        for (object_key, description) in text_objects {
            let mut lhs = keys(op_spec);
            if let Some(i) = single_key("i") {
                lhs.push(i);
            }
            if let Some(obj) = single_key(object_key) {
                lhs.push(obj);
            }
            let _ = engine.set_native_mapping(
                MapMode::Normal,
                lhs,
                format!("Inside {description}"),
                false,
                context.clone(),
            );
            let mut lhs = keys(op_spec);
            if let Some(a) = single_key("a") {
                lhs.push(a);
            }
            if let Some(obj) = single_key(object_key) {
                lhs.push(obj);
            }
            let _ = engine.set_native_mapping(
                MapMode::Normal,
                lhs,
                format!("Around {description}"),
                false,
                context.clone(),
            );
        }
        let mut g_g = keys(op_spec);
        if let Some(g) = single_key("g") {
            g_g.extend([g, g]);
        }
        let _ =
            engine.set_native_mapping(MapMode::Normal, g_g, "Go to line", false, context.clone());
    }
}

fn register_prompt_hints(engine: &mut MappingEngine, context: &MappingContext) {
    let editor = context.clone();
    // Normal prompt states.
    for (prefix, description) in [
        ("f", "Type a character to find forward"),
        ("F", "Type a character to find backward"),
        ("t", "Type a character to find before"),
        ("T", "Type a character to find after"),
    ] {
        register_prompt(
            engine,
            MapMode::Normal,
            prefix,
            "<char>",
            description,
            editor.clone(),
        );
        for op in ["d", "c", "y"] {
            register_prompt(
                engine,
                MapMode::Normal,
                &format!("{op}{prefix}"),
                "<char>",
                description,
                editor.clone(),
            );
        }
        register_prompt(
            engine,
            MapMode::Visual,
            prefix,
            "<char>",
            description,
            editor.clone(),
        );
    }
    register_prompt(
        engine,
        MapMode::Normal,
        "r",
        "<char>",
        "Replacement character",
        editor.clone(),
    );
    register_prompt(
        engine,
        MapMode::Visual,
        "r",
        "<char>",
        "Replacement character",
        editor.clone(),
    );
    register_prompt(
        engine,
        MapMode::Normal,
        "q",
        "a-z",
        "Record macro in register",
        editor.clone(),
    );
    register_prompt(
        engine,
        MapMode::Normal,
        "@",
        "a-z",
        "Replay macro from register",
        editor.clone(),
    );
    register_prompt(
        engine,
        MapMode::Normal,
        "@",
        "@",
        "Repeat most recent macro",
        editor.clone(),
    );
    register_prompt(
        engine,
        MapMode::Insert,
        "<C-r>",
        "a-z",
        "Insert named register",
        editor.clone(),
    );
    register_prompt(
        engine,
        MapMode::Insert,
        "<C-r>",
        "0-9",
        "Insert numbered register",
        editor.clone(),
    );
    register_prompt(
        engine,
        MapMode::Insert,
        "<C-r>",
        "+",
        "Insert system clipboard",
        editor.clone(),
    );
    register_prompt(
        engine,
        MapMode::Insert,
        "<C-r>",
        "*",
        "Insert selection clipboard",
        editor.clone(),
    );

    let register_entries: &[(&str, &str)] = &[
        ("a-z", "Named register"),
        ("A-Z", "Append to named register"),
        ("0-9", "Numbered register"),
        ("+", "System clipboard register"),
        ("*", "Selection clipboard register"),
        ("_", "Black-hole register"),
        ("-", "Small-delete register"),
        ("\"", "Unnamed register"),
    ];
    for (prefix, mode) in [
        ("\"", MapMode::Normal),
        ("\"", MapMode::Visual),
        ("d\"", MapMode::Normal),
        ("c\"", MapMode::Normal),
        ("y\"", MapMode::Normal),
    ] {
        for (key, description) in register_entries {
            register_prompt(engine, mode, prefix, key, description, editor.clone());
        }
    }

    let text_object_entries: &[(&str, &str)] = &[
        ("w", "Word"),
        ("\"", "Double-quoted string"),
        ("'", "Single-quoted string"),
        ("`", "Backtick string"),
        ("(", "Parentheses"),
        (")", "Parentheses"),
        ("b", "Parentheses"),
        ("[", "Brackets"),
        ("]", "Brackets"),
        ("{", "Braces"),
        ("}", "Braces"),
        ("B", "Braces"),
        ("<", "Angle brackets"),
        (">", "Angle brackets"),
    ];
    for prefix in ["i", "a"] {
        for (key, description) in text_object_entries {
            register_prompt(
                engine,
                MapMode::Visual,
                prefix,
                key,
                description,
                editor.clone(),
            );
        }
        for op in ["d", "c", "y"] {
            for (key, description) in text_object_entries {
                register_prompt(
                    engine,
                    MapMode::Normal,
                    &format!("{op}{prefix}"),
                    key,
                    description,
                    editor.clone(),
                );
            }
        }
    }
}
