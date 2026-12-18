//! Typed Ex command parsing and substitution syntax parsing.

use thiserror::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LineAddr {
    Number(usize),
    Current,
    Last,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RangeSpec {
    Whole,
    Visual,
    Lines { start: LineAddr, end: LineAddr },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SetScope {
    Set,
    SetLocal,
    SetGlobal,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SetItem {
    /// `option?`
    Query { name: String },
    /// `option=value`
    Assign { name: String, value: String },
    /// `option!`
    Invert { name: String },
    /// Bare token; core resolves `name`, `noname`, `invname`.
    Bare { name: String },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SetCommand {
    pub scope: SetScope,
    pub items: Vec<SetItem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapTarget {
    Normal,
    Visual,
    Insert,
    Command,
    Terminal,
    /// `:map` / `:noremap` / `:unmap` target both Normal and Visual.
    NormalVisual,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapActionKind {
    Set,
    Remove,
    Clear,
    List,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MapCommand {
    pub target: MapTarget,
    pub action: MapActionKind,
    /// True for `:noremap` family; ignored for Remove/Clear/List.
    pub recursive: bool,
    pub lhs: Option<String>,
    pub rhs: Option<String>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BufferTarget {
    Number(usize),
    Name(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ResizeAmount {
    Absolute(usize),
    Relative(i32),
    Reset,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FindKind {
    Files,
    Buffers,
    Recent,
    Directories,
    Grep,
    GitFiles,
    Commands,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SubstituteCommand {
    pub pattern: String,
    pub replacement: String,
    pub global: bool,
    pub ignore_case: bool,
    pub confirm: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ExCommand {
    Edit {
        path: Option<String>,
        bang: bool,
    },
    Write {
        path: Option<String>,
        bang: bool,
    },
    WriteQuit {
        bang: bool,
    },
    Exit {
        bang: bool,
    },
    Quit {
        bang: bool,
        all: bool,
    },
    Split {
        vertical: bool,
        path: Option<String>,
        bang: bool,
    },
    Close {
        bang: bool,
    },
    Only {
        bang: bool,
    },
    BNext {
        count: Option<usize>,
        bang: bool,
    },
    BPrevious {
        count: Option<usize>,
        bang: bool,
    },
    Buffer {
        target: BufferTarget,
    },
    Set(SetCommand),
    Pwd,
    Cd {
        path: Option<String>,
    },
    Terminal {
        command: Option<String>,
    },
    NoHighlightSearch,
    Help {
        topic: Option<String>,
    },
    /// `:sh` with no command argument.
    Shell,
    /// `:!command` non-interactive shell command.
    BangCommand {
        command: String,
    },
    RebuildExtensions,
    Substitute(SubstituteCommand),
    Map(MapCommand),
    ListBuffers,
    Find {
        kind: FindKind,
    },
    Directory {
        path: Option<String>,
        bang: bool,
    },
    DirectoryCopy {
        destination: String,
    },
    Messages {
        clear: bool,
    },
    Keymaps,
    Resize {
        vertical: bool,
        amount: ResizeAmount,
    },
    Unknown {
        name: String,
        bang: bool,
        args: String,
    },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExInvocation {
    pub range: Option<RangeSpec>,
    pub command: ExCommand,
}

#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum ExError {
    #[error("E471: Argument required")]
    ArgumentRequired,
    #[error("E488: Trailing characters: {0}")]
    TrailingCharacters(String),
    #[error("E464: Ambiguous use of '{0}'")]
    AmbiguousCommand(String),
    #[error("E492: Not an editor command: {0}")]
    NotACommand(String),
    #[error("E486: Pattern not found: {0}")]
    InvalidPattern(String),
    #[error("E475: Invalid argument: {0}")]
    InvalidArgument(String),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CommandKind {
    Edit,
    Write,
    WriteQuit,
    Exit,
    Quit,
    QuitAll,
    Split,
    VSplit,
    Close,
    Only,
    BNext,
    BPrevious,
    Buffer,
    Set,
    SetLocal,
    SetGlobal,
    Pwd,
    Cd,
    Terminal,
    NoHighlightSearch,
    Help,
    Shell,
    RebuildExtensions,
    Substitute,
    Map,
    ListBuffers,
    FindFiles,
    FindBuffers,
    FindRecent,
    FindDirectories,
    FindGrep,
    FindGitFiles,
    FindCommands,
    Directory,
    DirectoryCopy,
    Messages,
    Keymaps,
    Resize,
    Vertical,
}

struct CommandSpec {
    name: &'static str,
    aliases: &'static [&'static str],
    kind: CommandKind,
}

static COMMANDS: &[CommandSpec] = &[
    CommandSpec {
        name: "edit",
        aliases: &["e", "ed", "edi"],
        kind: CommandKind::Edit,
    },
    CommandSpec {
        name: "write",
        aliases: &["w", "wr", "wri", "writ"],
        kind: CommandKind::Write,
    },
    CommandSpec {
        name: "wq",
        aliases: &[],
        kind: CommandKind::WriteQuit,
    },
    CommandSpec {
        name: "xit",
        aliases: &["x"],
        kind: CommandKind::Exit,
    },
    CommandSpec {
        name: "quit",
        aliases: &["q", "qu", "qui"],
        kind: CommandKind::Quit,
    },
    CommandSpec {
        name: "qall",
        aliases: &["qa"],
        kind: CommandKind::QuitAll,
    },
    CommandSpec {
        name: "split",
        aliases: &["sp", "spl", "spli"],
        kind: CommandKind::Split,
    },
    CommandSpec {
        name: "vsplit",
        aliases: &["vs", "vsp", "vspl", "vspli"],
        kind: CommandKind::VSplit,
    },
    CommandSpec {
        name: "close",
        aliases: &["clo", "clos"],
        kind: CommandKind::Close,
    },
    CommandSpec {
        name: "only",
        aliases: &["on", "onl"],
        kind: CommandKind::Only,
    },
    CommandSpec {
        name: "bnext",
        aliases: &["bn"],
        kind: CommandKind::BNext,
    },
    CommandSpec {
        name: "bprevious",
        aliases: &["bprev", "bp"],
        kind: CommandKind::BPrevious,
    },
    CommandSpec {
        name: "buffer",
        aliases: &["b", "bu", "buf", "buff"],
        kind: CommandKind::Buffer,
    },
    CommandSpec {
        name: "buffers",
        aliases: &[],
        kind: CommandKind::ListBuffers,
    },
    CommandSpec {
        name: "ls",
        aliases: &[],
        kind: CommandKind::ListBuffers,
    },
    CommandSpec {
        name: "set",
        aliases: &["se"],
        kind: CommandKind::Set,
    },
    CommandSpec {
        name: "setlocal",
        aliases: &["setl", "setlo"],
        kind: CommandKind::SetLocal,
    },
    CommandSpec {
        name: "setglobal",
        aliases: &["setg", "setgl"],
        kind: CommandKind::SetGlobal,
    },
    CommandSpec {
        name: "pwd",
        aliases: &[],
        kind: CommandKind::Pwd,
    },
    CommandSpec {
        name: "cd",
        aliases: &[],
        kind: CommandKind::Cd,
    },
    CommandSpec {
        name: "terminal",
        aliases: &["ter", "term", "termin"],
        kind: CommandKind::Terminal,
    },
    CommandSpec {
        name: "nohlsearch",
        aliases: &["noh", "nohl"],
        kind: CommandKind::NoHighlightSearch,
    },
    CommandSpec {
        name: "help",
        aliases: &["h", "he", "hel"],
        kind: CommandKind::Help,
    },
    CommandSpec {
        name: "sh",
        aliases: &[],
        kind: CommandKind::Shell,
    },
    CommandSpec {
        name: "LugideRebuild",
        aliases: &[],
        kind: CommandKind::RebuildExtensions,
    },
    CommandSpec {
        name: "substitute",
        aliases: &["s", "su", "sub", "subs"],
        kind: CommandKind::Substitute,
    },
    CommandSpec {
        name: "map",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "nmap",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "vmap",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "xmap",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "imap",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "cmap",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "tmap",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "noremap",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "nnoremap",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "vnoremap",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "xnoremap",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "inoremap",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "cnoremap",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "tnoremap",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "unmap",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "nunmap",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "vunmap",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "xunmap",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "iunmap",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "cunmap",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "tunmap",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "mapclear",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "nmapclear",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "vmapclear",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "xmapclear",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "imapclear",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "cmapclear",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "tmapclear",
        aliases: &[],
        kind: CommandKind::Map,
    },
    CommandSpec {
        name: "findfiles",
        aliases: &["FindFiles"],
        kind: CommandKind::FindFiles,
    },
    CommandSpec {
        name: "findbuffers",
        aliases: &["FindBuffers"],
        kind: CommandKind::FindBuffers,
    },
    CommandSpec {
        name: "findrecent",
        aliases: &["FindRecent"],
        kind: CommandKind::FindRecent,
    },
    CommandSpec {
        name: "finddirectories",
        aliases: &["FindDirectories"],
        kind: CommandKind::FindDirectories,
    },
    CommandSpec {
        name: "findgrep",
        aliases: &["FindGrep", "Grep", "livegrep"],
        kind: CommandKind::FindGrep,
    },
    CommandSpec {
        name: "findgitfiles",
        aliases: &["FindGitFiles", "GitFiles"],
        kind: CommandKind::FindGitFiles,
    },
    CommandSpec {
        name: "findcommands",
        aliases: &["FindCommands", "Commands"],
        kind: CommandKind::FindCommands,
    },
    CommandSpec {
        name: "directory",
        aliases: &["Directory", "dir", "oil", "Oil"],
        kind: CommandKind::Directory,
    },
    CommandSpec {
        name: "directorycopy",
        aliases: &["DirectoryCopy", "dircopy"],
        kind: CommandKind::DirectoryCopy,
    },
    CommandSpec {
        name: "messages",
        aliases: &["Messages", "msg", "msgs"],
        kind: CommandKind::Messages,
    },
    CommandSpec {
        name: "keymaps",
        aliases: &["Keymaps", "whichkey", "WhichKey"],
        kind: CommandKind::Keymaps,
    },
    CommandSpec {
        name: "resize",
        aliases: &["res"],
        kind: CommandKind::Resize,
    },
    CommandSpec {
        name: "vertical",
        aliases: &[],
        kind: CommandKind::Vertical,
    },
];

/// Parse the text after `:` into a typed Ex invocation.
pub fn parse(input: &str) -> Result<ExInvocation, ExError> {
    let trimmed = input.trim();
    if trimmed.is_empty() {
        return Err(ExError::ArgumentRequired);
    }

    let (range, rest) = parse_range_prefix(trimmed)?;
    let rest = skip_ws(rest);
    if rest.is_empty() {
        return Err(ExError::ArgumentRequired);
    }

    if let Some(command) = rest.strip_prefix('!') {
        return Ok(ExInvocation {
            range,
            command: ExCommand::BangCommand {
                command: command.trim().to_string(),
            },
        });
    }

    let mut name_end = 0usize;
    for (index, ch) in rest.char_indices() {
        if ch.is_ascii_alphabetic() {
            name_end = index + ch.len_utf8();
        } else {
            break;
        }
    }
    let name = &rest[..name_end];
    let mut after = &rest[name_end..];
    let spec = if name.is_empty() {
        None
    } else {
        resolve_command(name)?
    };
    let is_substitute = matches!(spec, Some(found) if found.kind == CommandKind::Substitute);
    let bang = if is_substitute {
        false
    } else {
        match after.strip_prefix('!') {
            Some(stripped) => {
                after = stripped;
                true
            }
            None => false,
        }
    };
    let args = after.trim();

    let Some(spec) = spec else {
        return Ok(ExInvocation {
            range,
            command: ExCommand::Unknown {
                name: name.to_string(),
                bang,
                args: args.to_string(),
            },
        });
    };

    let command = match spec.kind {
        CommandKind::Edit => ExCommand::Edit {
            path: non_empty_arg(args),
            bang,
        },
        CommandKind::Write => ExCommand::Write {
            path: non_empty_arg(args),
            bang,
        },
        CommandKind::WriteQuit => {
            check_no_args(args, bang, true)?;
            ExCommand::WriteQuit { bang }
        }
        CommandKind::Exit => {
            check_no_args(args, bang, true)?;
            ExCommand::Exit { bang }
        }
        CommandKind::Quit => {
            check_no_args(args, bang, true)?;
            ExCommand::Quit { bang, all: false }
        }
        CommandKind::QuitAll => {
            check_no_args(args, bang, true)?;
            ExCommand::Quit { bang, all: true }
        }
        CommandKind::Split => ExCommand::Split {
            vertical: false,
            path: non_empty_arg(args),
            bang,
        },
        CommandKind::VSplit => ExCommand::Split {
            vertical: true,
            path: non_empty_arg(args),
            bang,
        },
        CommandKind::Close => {
            check_no_args(args, bang, true)?;
            ExCommand::Close { bang }
        }
        CommandKind::Only => {
            check_no_args(args, bang, true)?;
            ExCommand::Only { bang }
        }
        CommandKind::BNext => ExCommand::BNext {
            count: parse_count_arg(args)?,
            bang,
        },
        CommandKind::BPrevious => ExCommand::BPrevious {
            count: parse_count_arg(args)?,
            bang,
        },
        CommandKind::Buffer => {
            reject_bang(bang)?;
            if args.is_empty() {
                return Err(ExError::ArgumentRequired);
            }
            let target = if let Ok(number) = args.parse::<usize>() {
                BufferTarget::Number(number)
            } else {
                BufferTarget::Name(args.to_string())
            };
            ExCommand::Buffer { target }
        }
        CommandKind::Set => {
            reject_bang(bang)?;
            ExCommand::Set(SetCommand {
                scope: SetScope::Set,
                items: parse_set_items(args)?,
            })
        }
        CommandKind::SetLocal => {
            reject_bang(bang)?;
            ExCommand::Set(SetCommand {
                scope: SetScope::SetLocal,
                items: parse_set_items(args)?,
            })
        }
        CommandKind::SetGlobal => {
            reject_bang(bang)?;
            ExCommand::Set(SetCommand {
                scope: SetScope::SetGlobal,
                items: parse_set_items(args)?,
            })
        }
        CommandKind::Pwd => {
            check_no_args(args, bang, false)?;
            ExCommand::Pwd
        }
        CommandKind::Cd => {
            reject_bang(bang)?;
            ExCommand::Cd {
                path: non_empty_arg(args),
            }
        }
        CommandKind::Terminal => {
            reject_bang(bang)?;
            ExCommand::Terminal {
                command: non_empty_arg(args),
            }
        }
        CommandKind::NoHighlightSearch => {
            check_no_args(args, bang, false)?;
            ExCommand::NoHighlightSearch
        }
        CommandKind::Help => {
            reject_bang(bang)?;
            ExCommand::Help {
                topic: non_empty_arg(args),
            }
        }
        CommandKind::Shell => {
            check_no_args(args, bang, false)?;
            ExCommand::Shell
        }
        CommandKind::RebuildExtensions => {
            check_no_args(args, bang, false)?;
            ExCommand::RebuildExtensions
        }
        CommandKind::Substitute => {
            reject_bang(bang)?;
            ExCommand::Substitute(parse_substitute(args)?)
        }
        CommandKind::Map => {
            reject_bang(bang)?;
            ExCommand::Map(parse_map(spec.name, args)?)
        }
        CommandKind::ListBuffers => {
            check_no_args(args, bang, false)?;
            ExCommand::ListBuffers
        }
        CommandKind::FindFiles => {
            check_no_args(args, bang, false)?;
            ExCommand::Find {
                kind: FindKind::Files,
            }
        }
        CommandKind::FindBuffers => {
            check_no_args(args, bang, false)?;
            ExCommand::Find {
                kind: FindKind::Buffers,
            }
        }
        CommandKind::FindRecent => {
            check_no_args(args, bang, false)?;
            ExCommand::Find {
                kind: FindKind::Recent,
            }
        }
        CommandKind::FindDirectories => {
            check_no_args(args, bang, false)?;
            ExCommand::Find {
                kind: FindKind::Directories,
            }
        }
        CommandKind::FindGrep => {
            check_no_args(args, bang, false)?;
            ExCommand::Find {
                kind: FindKind::Grep,
            }
        }
        CommandKind::FindGitFiles => {
            check_no_args(args, bang, false)?;
            ExCommand::Find {
                kind: FindKind::GitFiles,
            }
        }
        CommandKind::FindCommands => {
            check_no_args(args, bang, false)?;
            ExCommand::Find {
                kind: FindKind::Commands,
            }
        }
        CommandKind::Directory => ExCommand::Directory {
            path: non_empty_arg(args),
            bang,
        },
        CommandKind::DirectoryCopy => {
            reject_bang(bang)?;
            if args.is_empty() {
                return Err(ExError::ArgumentRequired);
            }
            ExCommand::DirectoryCopy {
                destination: args.to_string(),
            }
        }
        CommandKind::Messages => {
            reject_bang(bang)?;
            let clear = match args {
                "" => false,
                "clear" => true,
                other => return Err(ExError::InvalidArgument(other.to_string())),
            };
            ExCommand::Messages { clear }
        }
        CommandKind::Keymaps => {
            check_no_args(args, bang, false)?;
            ExCommand::Keymaps
        }
        CommandKind::Resize => {
            reject_bang(bang)?;
            let amount = parse_resize_amount(args)?;
            ExCommand::Resize {
                vertical: false,
                amount,
            }
        }
        CommandKind::Vertical => {
            reject_bang(bang)?;
            if args.is_empty() {
                return Err(ExError::ArgumentRequired);
            }
            let (subcommand, rest) = split_first_token(args);
            if subcommand != "resize" && subcommand != "res" {
                return Err(ExError::InvalidArgument(args.to_string()));
            }
            let amount = parse_resize_amount(rest)?;
            ExCommand::Resize {
                vertical: true,
                amount,
            }
        }
    };

    Ok(ExInvocation { range, command })
}

/// Parse a `:substitute` argument string (the part after the command name).
pub fn parse_substitute(args: &str) -> Result<SubstituteCommand, ExError> {
    let input = args.trim_start();
    if input.is_empty() {
        return Err(ExError::ArgumentRequired);
    }
    let Some(delimiter) = input.chars().next() else {
        return Err(ExError::ArgumentRequired);
    };
    if delimiter.is_alphanumeric() || delimiter.is_whitespace() || delimiter == '\\' {
        return Err(ExError::InvalidArgument(args.trim().to_string()));
    }

    let after_delimiter = &input[delimiter.len_utf8()..];
    let (pattern, after_pattern, pattern_closed) = scan_segment(after_delimiter, delimiter);
    if !pattern_closed {
        return Err(ExError::InvalidArgument(format!(
            "missing delimiter after substitute pattern: {}",
            args.trim()
        )));
    }
    let (replacement, trailing, _closing) = scan_segment(after_pattern, delimiter);

    let mut global = false;
    let mut ignore_case = false;
    let mut confirm = false;
    for flag in trailing.chars() {
        match flag {
            'g' => global = true,
            'i' => ignore_case = true,
            'c' => confirm = true,
            ch if ch.is_whitespace() => {}
            other => {
                return Err(ExError::InvalidArgument(format!(
                    "unknown substitute flag '{other}'"
                )));
            }
        }
    }

    Ok(SubstituteCommand {
        pattern,
        replacement,
        global,
        ignore_case,
        confirm,
    })
}

/// All canonical Ex command names (plus app-level commands) for the Commands
/// finder source. Sorted and deduplicated.
pub fn command_names() -> Vec<String> {
    let mut names: Vec<String> = COMMANDS.iter().map(|spec| spec.name.to_string()).collect();
    for extra in [
        "LugideConfigInit",
        "LugideMigrateConfig",
        "TerminalToggle",
        "TerminalClose",
    ] {
        names.push(extra.to_string());
    }
    names.sort_by_key(|name| name.to_ascii_lowercase());
    names.dedup();
    names
}

/// Return command-name completions for the first Ex token.
///
/// Only canonical names and explicit aliases are considered; no separate
/// "FindFile" alias exists (the fuzzy finder command is `findfiles`).
pub fn complete_command_names(prefix: &str) -> Vec<String> {
    let trimmed = prefix.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    let lower = trimmed.to_ascii_lowercase();
    let prefer_alias = trimmed.chars().any(|ch| ch.is_ascii_uppercase());
    let mut matches: Vec<String> = Vec::new();
    let mut add = |candidate: &str| {
        if candidate.to_ascii_lowercase().starts_with(&lower)
            && !matches.iter().any(|existing| existing == candidate)
        {
            matches.push(candidate.to_string());
        }
    };
    for spec in COMMANDS {
        let canonical = spec.name;
        if prefer_alias {
            let alias = spec
                .aliases
                .iter()
                .find(|alias| alias.to_ascii_lowercase().starts_with(&lower))
                .copied();
            match alias {
                Some(alias) => add(alias),
                None => add(canonical),
            }
        } else {
            add(canonical);
        }
    }
    for extra in [
        "LugideConfigInit",
        "LugideMigrateConfig",
        "TerminalToggle",
        "TerminalClose",
    ] {
        if extra.to_ascii_lowercase().starts_with(&lower) {
            add(extra);
        }
    }
    matches.sort_by(|a, b| {
        a.len()
            .cmp(&b.len())
            .then_with(|| a.to_ascii_lowercase().cmp(&b.to_ascii_lowercase()))
    });
    matches.truncate(8);
    matches
}

fn resolve_command(name: &str) -> Result<Option<&'static CommandSpec>, ExError> {
    // There is intentionally no standalone `FindFile` command or alias; the
    // requested fuzzy finder is `findfiles` / `FindFiles` only.
    if name.eq_ignore_ascii_case("findfile") {
        return Ok(None);
    }
    if let Some(spec) = COMMANDS
        .iter()
        .find(|spec| spec.name == name || spec.aliases.contains(&name))
    {
        return Ok(Some(spec));
    }
    let mut prefix_matches = COMMANDS.iter().filter(|spec| {
        spec.name.chars().all(|ch| ch.is_ascii_lowercase()) && spec.name.starts_with(name)
    });
    let first = prefix_matches.next();
    match (first, prefix_matches.next()) {
        (None, _) => Ok(None),
        (Some(spec), None) => Ok(Some(spec)),
        (Some(_), Some(_)) => Err(ExError::AmbiguousCommand(name.to_string())),
    }
}

fn parse_range_prefix(input: &str) -> Result<(Option<RangeSpec>, &str), ExError> {
    if let Some(rest) = input.strip_prefix('%') {
        return Ok((Some(RangeSpec::Whole), rest));
    }
    if let Some(rest) = input.strip_prefix("'<,'>") {
        return Ok((Some(RangeSpec::Visual), rest));
    }
    let Some((start, after_start)) = parse_line_addr(input)? else {
        return Ok((None, input));
    };
    let after_start_trimmed = skip_ws(after_start);
    let Some(first_separator) = after_start_trimmed.as_bytes().first().copied() else {
        return Ok((Some(RangeSpec::Lines { start, end: start }), after_start));
    };
    if first_separator == b',' || first_separator == b';' {
        let after_separator = &after_start_trimmed[1..];
        let after_separator_trimmed = skip_ws(after_separator);
        if let Some((end, after_end)) = parse_line_addr(after_separator_trimmed)? {
            return Ok((Some(RangeSpec::Lines { start, end }), after_end));
        }
        return Err(ExError::InvalidArgument(input.to_string()));
    }
    Ok((Some(RangeSpec::Lines { start, end: start }), after_start))
}

fn parse_line_addr(input: &str) -> Result<Option<(LineAddr, &str)>, ExError> {
    let bytes = input.as_bytes();
    let Some(&first) = bytes.first() else {
        return Ok(None);
    };

    let (mut addr, mut pos) = if first.is_ascii_digit() {
        let mut end = 1usize;
        while end < bytes.len() && bytes[end].is_ascii_digit() {
            end += 1;
        }
        let digits = &input[..end];
        let number = digits
            .parse::<usize>()
            .map_err(|_| ExError::InvalidArgument(digits.to_string()))?;
        (LineAddr::Number(number), end)
    } else if first == b'.' {
        (LineAddr::Current, 1)
    } else if first == b'$' {
        (LineAddr::Last, 1)
    } else {
        return Ok(None);
    };

    loop {
        let rest = &input[pos..];
        let rest_trimmed = skip_ws(rest);
        let Some(&sign_byte) = rest_trimmed.as_bytes().first() else {
            break;
        };
        if sign_byte != b'+' && sign_byte != b'-' {
            break;
        }
        let whitespace_before = rest.len() - rest_trimmed.len();
        let sign_pos = pos + whitespace_before;
        let after_sign_start = sign_pos + 1;
        let after_sign = &input[after_sign_start..];
        let after_sign_trimmed = skip_ws(after_sign);
        let whitespace_after = after_sign.len() - after_sign_trimmed.len();
        let digits_start = after_sign_start + whitespace_after;
        let digit_bytes = &input.as_bytes()[digits_start..];
        let mut digit_len = 0usize;
        while digit_len < digit_bytes.len() && digit_bytes[digit_len].is_ascii_digit() {
            digit_len += 1;
        }
        if digit_len == 0 {
            return Err(ExError::InvalidArgument(input.to_string()));
        }
        let digits = &input[digits_start..digits_start + digit_len];
        let magnitude = digits
            .parse::<usize>()
            .map_err(|_| ExError::InvalidArgument(digits.to_string()))?;
        if let LineAddr::Number(number) = addr {
            addr = if sign_byte == b'+' {
                LineAddr::Number(
                    number
                        .checked_add(magnitude)
                        .ok_or_else(|| ExError::InvalidArgument(digits.to_string()))?,
                )
            } else {
                LineAddr::Number(number.saturating_sub(magnitude))
            };
        }
        pos = digits_start + digit_len;
    }

    Ok(Some((addr, &input[pos..])))
}

fn parse_set_items(args: &str) -> Result<Vec<SetItem>, ExError> {
    let mut items = Vec::new();
    for token in args.split_whitespace() {
        if let Some(name) = token.strip_suffix('?') {
            if name.is_empty() {
                return Err(ExError::InvalidArgument(token.to_string()));
            }
            items.push(SetItem::Query {
                name: name.to_string(),
            });
        } else if let Some((name, value)) = token.split_once('=') {
            if name.is_empty() {
                return Err(ExError::InvalidArgument(token.to_string()));
            }
            items.push(SetItem::Assign {
                name: name.to_string(),
                value: value.to_string(),
            });
        } else if let Some(name) = token.strip_suffix('!') {
            if name.is_empty() {
                return Err(ExError::InvalidArgument(token.to_string()));
            }
            items.push(SetItem::Invert {
                name: name.to_string(),
            });
        } else {
            items.push(SetItem::Bare {
                name: token.to_string(),
            });
        }
    }
    Ok(items)
}

fn parse_count_arg(args: &str) -> Result<Option<usize>, ExError> {
    let trimmed = args.trim();
    if trimmed.is_empty() {
        return Ok(None);
    }
    let bytes = trimmed.as_bytes();
    let mut end = 0usize;
    while end < bytes.len() && bytes[end].is_ascii_digit() {
        end += 1;
    }
    if end == 0 {
        return Err(ExError::InvalidArgument(trimmed.to_string()));
    }
    let digits = &trimmed[..end];
    let count = digits
        .parse::<usize>()
        .map_err(|_| ExError::InvalidArgument(trimmed.to_string()))?;
    if !trimmed[end..].trim().is_empty() {
        return Err(ExError::InvalidArgument(trimmed.to_string()));
    }
    Ok(Some(count))
}

fn parse_resize_amount(args: &str) -> Result<ResizeAmount, ExError> {
    let arg = args.trim();
    if arg.is_empty() {
        return Ok(ResizeAmount::Reset);
    }
    let bytes = arg.as_bytes();
    let first = bytes.first().copied();
    if first == Some(b'+') || first == Some(b'-') {
        let digits = &arg[1..];
        if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
            return Err(ExError::InvalidArgument(arg.to_string()));
        }
        let magnitude = digits
            .parse::<i64>()
            .map_err(|_| ExError::InvalidArgument(arg.to_string()))?;
        let signed = if first == Some(b'-') {
            -magnitude
        } else {
            magnitude
        };
        if signed < i32::MIN as i64 || signed > i32::MAX as i64 {
            return Err(ExError::InvalidArgument(arg.to_string()));
        }
        Ok(ResizeAmount::Relative(signed as i32))
    } else if bytes.iter().all(|byte| byte.is_ascii_digit()) {
        let absolute = arg
            .parse::<usize>()
            .map_err(|_| ExError::InvalidArgument(arg.to_string()))?;
        Ok(ResizeAmount::Absolute(absolute))
    } else {
        Err(ExError::InvalidArgument(arg.to_string()))
    }
}

fn parse_map(name: &str, args: &str) -> Result<MapCommand, ExError> {
    let (target, action, recursive) = decompose_map_name(name);
    match action {
        MapActionKind::Set => {
            if args.is_empty() {
                Ok(MapCommand {
                    target,
                    action: MapActionKind::List,
                    recursive,
                    lhs: None,
                    rhs: None,
                })
            } else {
                let (lhs, rhs) = split_first_token(args);
                if lhs.is_empty() || rhs.is_empty() {
                    return Err(ExError::ArgumentRequired);
                }
                Ok(MapCommand {
                    target,
                    action: MapActionKind::Set,
                    recursive,
                    lhs: Some(lhs.to_string()),
                    rhs: Some(rhs.to_string()),
                })
            }
        }
        MapActionKind::Remove => {
            if args.is_empty() {
                return Err(ExError::ArgumentRequired);
            }
            let (lhs, rest) = split_first_token(args);
            if lhs.is_empty() {
                return Err(ExError::ArgumentRequired);
            }
            if !rest.is_empty() {
                return Err(ExError::TrailingCharacters(rest.to_string()));
            }
            Ok(MapCommand {
                target,
                action: MapActionKind::Remove,
                recursive: false,
                lhs: Some(lhs.to_string()),
                rhs: None,
            })
        }
        MapActionKind::Clear => {
            if !args.is_empty() {
                return Err(ExError::TrailingCharacters(args.to_string()));
            }
            Ok(MapCommand {
                target,
                action: MapActionKind::Clear,
                recursive: false,
                lhs: None,
                rhs: None,
            })
        }
        MapActionKind::List => Ok(MapCommand {
            target,
            action: MapActionKind::List,
            recursive: false,
            lhs: None,
            rhs: None,
        }),
    }
}

fn decompose_map_name(name: &str) -> (MapTarget, MapActionKind, bool) {
    if let Some(prefix) = name.strip_suffix("mapclear") {
        (map_target(prefix), MapActionKind::Clear, false)
    } else if let Some(prefix) = name.strip_suffix("noremap") {
        (map_target(prefix), MapActionKind::Set, false)
    } else if let Some(prefix) = name.strip_suffix("unmap") {
        (map_target(prefix), MapActionKind::Remove, false)
    } else if let Some(prefix) = name.strip_suffix("map") {
        (map_target(prefix), MapActionKind::Set, true)
    } else {
        (MapTarget::NormalVisual, MapActionKind::List, false)
    }
}

fn map_target(prefix: &str) -> MapTarget {
    match prefix {
        "" => MapTarget::NormalVisual,
        "n" => MapTarget::Normal,
        "v" | "x" => MapTarget::Visual,
        "i" => MapTarget::Insert,
        "c" => MapTarget::Command,
        "t" => MapTarget::Terminal,
        _ => MapTarget::NormalVisual,
    }
}

fn scan_segment(input: &str, delimiter: char) -> (String, &str, bool) {
    let mut output = String::new();
    let mut chars = input.char_indices().peekable();
    while let Some((index, ch)) = chars.next() {
        if ch == '\\' {
            match chars.peek().copied() {
                Some((_, next)) if next == delimiter => {
                    output.push(delimiter);
                    chars.next();
                }
                Some((_, next)) => {
                    output.push('\\');
                    output.push(next);
                    chars.next();
                }
                None => output.push('\\'),
            }
        } else if ch == delimiter {
            return (output, &input[index + ch.len_utf8()..], true);
        } else {
            output.push(ch);
        }
    }
    (output, "", false)
}

fn non_empty_arg(args: &str) -> Option<String> {
    if args.is_empty() {
        None
    } else {
        Some(args.to_string())
    }
}

fn reject_bang(bang: bool) -> Result<(), ExError> {
    if bang {
        Err(ExError::InvalidArgument("!".to_string()))
    } else {
        Ok(())
    }
}

fn check_no_args(args: &str, bang: bool, allow_bang: bool) -> Result<(), ExError> {
    if bang && !allow_bang {
        return Err(ExError::InvalidArgument("!".to_string()));
    }
    if !args.is_empty() {
        return Err(ExError::TrailingCharacters(args.to_string()));
    }
    Ok(())
}

fn split_first_token(input: &str) -> (&str, &str) {
    let trimmed = input.trim();
    match trimmed.find(|ch: char| ch.is_whitespace()) {
        Some(index) => (&trimmed[..index], trimmed[index..].trim()),
        None => (trimmed, ""),
    }
}

fn skip_ws(input: &str) -> &str {
    input.trim_start_matches(|ch: char| ch.is_whitespace())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn findfile_alias_is_removed_while_fuzzy_finder_remains() {
        let fuzzy = parse("FindFiles").expect("findfiles parses");
        assert!(matches!(
            fuzzy.command,
            ExCommand::Find {
                kind: FindKind::Files
            }
        ));
        let lower = parse("findfiles").expect("lowercase findfiles parses");
        assert!(matches!(
            lower.command,
            ExCommand::Find {
                kind: FindKind::Files
            }
        ));
        for spelling in ["FindFile", "findfile"] {
            let invocation = parse(spelling).expect("unknown command still parses as Unknown");
            assert!(
                matches!(invocation.command, ExCommand::Unknown { .. }),
                "{spelling} must not resolve to a Find File command"
            );
        }
        let completions = complete_command_names("FindFiles");
        assert!(completions.iter().any(|name| name == "FindFiles"));
        assert!(complete_command_names("zzz").is_empty());
    }

    #[test]
    fn command_completions_include_useful_editor_commands() {
        let completions = complete_command_names("mes");
        assert!(completions.iter().any(|name| name == "messages"));
        let completions = complete_command_names("Terminal");
        assert!(completions.iter().any(|name| name == "TerminalToggle"));
        assert!(completions.iter().any(|name| name == "TerminalClose"));
        let uppercase = complete_command_names("Fin");
        assert!(uppercase
            .iter()
            .all(|name| !name.eq_ignore_ascii_case("findfile")));
        let names = command_names();
        for expected in [
            "findfiles",
            "findbuffers",
            "findrecent",
            "finddirectories",
            "findgrep",
            "findgitfiles",
            "findcommands",
        ] {
            assert!(
                names.iter().any(|name| name == expected),
                "missing {expected}"
            );
        }
        assert!(!names
            .iter()
            .any(|name| name.eq_ignore_ascii_case("findfile")));
    }

    #[test]
    fn extra_finder_sources_parse_to_their_kinds() {
        for (spec, kind) in [
            ("FindGrep", FindKind::Grep),
            ("Grep", FindKind::Grep),
            ("FindGitFiles", FindKind::GitFiles),
            ("FindCommands", FindKind::Commands),
        ] {
            let invocation = parse(spec).unwrap_or_else(|err| panic!("{spec}: {err}"));
            assert!(matches!(invocation.command, ExCommand::Find { kind: got } if got == kind));
        }
    }
}
