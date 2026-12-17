use std::path::Path;

use tree_sitter::Language;

/// Identifies a supported language (or plain text fallback).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default)]
pub enum LanguageId {
    Rust,
    JavaScript,
    TypeScript,
    Tsx,
    Python,
    C,
    Cpp,
    Go,
    Json,
    Toml,
    Markdown,
    Bash,
    Html,
    Css,
    Yaml,
    #[default]
    Plain,
}

impl LanguageId {
    pub fn name(self) -> &'static str {
        match self {
            Self::Rust => "rust",
            Self::JavaScript => "javascript",
            Self::TypeScript => "typescript",
            Self::Tsx => "tsx",
            Self::Python => "python",
            Self::C => "c",
            Self::Cpp => "cpp",
            Self::Go => "go",
            Self::Json => "json",
            Self::Toml => "toml",
            Self::Markdown => "markdown",
            Self::Bash => "bash",
            Self::Html => "html",
            Self::Css => "css",
            Self::Yaml => "yaml",
            Self::Plain => "plain",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Rust => "Rust",
            Self::JavaScript => "JavaScript",
            Self::TypeScript => "TypeScript",
            Self::Tsx => "TSX",
            Self::Python => "Python",
            Self::C => "C",
            Self::Cpp => "C++",
            Self::Go => "Go",
            Self::Json => "JSON",
            Self::Toml => "TOML",
            Self::Markdown => "Markdown",
            Self::Bash => "Bash",
            Self::Html => "HTML",
            Self::Css => "CSS",
            Self::Yaml => "YAML",
            Self::Plain => "Plain Text",
        }
    }

    pub fn from_name(name: &str) -> Option<Self> {
        let normalized = name.trim().to_ascii_lowercase();
        match normalized.as_str() {
            "rust" | "rs" => Some(Self::Rust),
            "javascript" | "js" | "jsx" | "mjs" | "cjs" | "node" => Some(Self::JavaScript),
            "typescript" | "ts" | "mts" | "cts" => Some(Self::TypeScript),
            "tsx" => Some(Self::Tsx),
            "python" | "py" | "python3" => Some(Self::Python),
            "c" => Some(Self::C),
            "cpp" | "c++" | "cxx" | "cplusplus" => Some(Self::Cpp),
            "go" | "golang" => Some(Self::Go),
            "json" | "jsonc" => Some(Self::Json),
            "toml" => Some(Self::Toml),
            "markdown" | "md" => Some(Self::Markdown),
            "bash" | "sh" | "shell" | "zsh" => Some(Self::Bash),
            "html" | "htm" => Some(Self::Html),
            "css" => Some(Self::Css),
            "yaml" | "yml" => Some(Self::Yaml),
            "plain" | "text" | "txt" | "plaintext" | "none" => Some(Self::Plain),
            _ => None,
        }
    }

    pub fn language(self) -> Option<Language> {
        language(self)
    }

    /// Detect a language from path, shebang, or conservative content fallback.
    pub fn detect(path: Option<&Path>, content: &str) -> Self {
        if let Some(path) = path {
            if let Some(id) = detect_from_path(path) {
                return id;
            }
        }
        if let Some(id) = detect_from_shebang(content) {
            return id;
        }
        detect_from_content(content)
    }
}

impl std::fmt::Display for LanguageId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.display_name())
    }
}

/// Resolve the bundled Tree-sitter grammar for a language (`None` for Plain).
pub fn language(id: LanguageId) -> Option<Language> {
    match id {
        LanguageId::Rust => Some(tree_sitter_rust::LANGUAGE.into()),
        LanguageId::JavaScript => Some(tree_sitter_javascript::LANGUAGE.into()),
        LanguageId::TypeScript => Some(tree_sitter_typescript::LANGUAGE_TYPESCRIPT.into()),
        LanguageId::Tsx => Some(tree_sitter_typescript::LANGUAGE_TSX.into()),
        LanguageId::Python => Some(tree_sitter_python::LANGUAGE.into()),
        LanguageId::C => Some(tree_sitter_c::LANGUAGE.into()),
        LanguageId::Cpp => Some(tree_sitter_cpp::LANGUAGE.into()),
        LanguageId::Go => Some(tree_sitter_go::LANGUAGE.into()),
        LanguageId::Json => Some(tree_sitter_json::LANGUAGE.into()),
        LanguageId::Toml => Some(tree_sitter_toml_ng::LANGUAGE.into()),
        LanguageId::Markdown => Some(tree_sitter_md::LANGUAGE.into()),
        LanguageId::Bash => Some(tree_sitter_bash::LANGUAGE.into()),
        LanguageId::Html => Some(tree_sitter_html::LANGUAGE.into()),
        LanguageId::Css => Some(tree_sitter_css::LANGUAGE.into()),
        LanguageId::Yaml => Some(tree_sitter_yaml::LANGUAGE.into()),
        LanguageId::Plain => None,
    }
}

/// The highlight query bundled with each grammar crate.
pub fn bundled_highlight_query(id: LanguageId) -> Option<&'static str> {
    match id {
        LanguageId::Rust => Some(tree_sitter_rust::HIGHLIGHTS_QUERY),
        LanguageId::JavaScript => Some(tree_sitter_javascript::HIGHLIGHT_QUERY),
        LanguageId::TypeScript | LanguageId::Tsx => Some(tree_sitter_typescript::HIGHLIGHTS_QUERY),
        LanguageId::Python => Some(tree_sitter_python::HIGHLIGHTS_QUERY),
        LanguageId::C => Some(tree_sitter_c::HIGHLIGHT_QUERY),
        LanguageId::Cpp => Some(tree_sitter_cpp::HIGHLIGHT_QUERY),
        LanguageId::Go => Some(tree_sitter_go::HIGHLIGHTS_QUERY),
        LanguageId::Json => Some(tree_sitter_json::HIGHLIGHTS_QUERY),
        LanguageId::Toml => Some(tree_sitter_toml_ng::HIGHLIGHTS_QUERY),
        LanguageId::Markdown => Some(tree_sitter_md::HIGHLIGHT_QUERY_BLOCK),
        LanguageId::Bash => Some(tree_sitter_bash::HIGHLIGHT_QUERY),
        LanguageId::Html => Some(tree_sitter_html::HIGHLIGHTS_QUERY),
        LanguageId::Css => Some(tree_sitter_css::HIGHLIGHTS_QUERY),
        LanguageId::Yaml => Some(tree_sitter_yaml::HIGHLIGHTS_QUERY),
        LanguageId::Plain => None,
    }
}

/// Convenience registry for grammar, query, and detection lookups.
#[derive(Debug, Clone, Copy, Default)]
pub struct LanguageRegistry;

impl LanguageRegistry {
    pub fn new() -> Self {
        Self
    }

    pub fn language(&self, id: LanguageId) -> Option<Language> {
        language(id)
    }

    pub fn language_for_name(&self, name: &str) -> Option<Language> {
        LanguageId::from_name(name).and_then(language)
    }

    pub fn highlight_query(&self, id: LanguageId) -> Option<&'static str> {
        bundled_highlight_query(id)
    }

    pub fn detect(&self, path: Option<&Path>, content: &str) -> LanguageId {
        LanguageId::detect(path, content)
    }
}

fn detect_from_path(path: &Path) -> Option<LanguageId> {
    let file_name = path.file_name()?.to_str()?.to_ascii_lowercase();
    match file_name.as_str() {
        "cargo.toml" | "cargo.lock" | "pyproject.toml" | "rustfmt.toml" | "clippy.toml" => {
            return Some(LanguageId::Toml)
        }
        "package.json" | "tsconfig.json" | "jsconfig.json" => return Some(LanguageId::Json),
        ".bashrc" | ".bash_profile" | ".bash_login" | ".profile" | ".zshrc" | "pkgbuild"
        | "bashrc" => return Some(LanguageId::Bash),
        _ => {}
    }

    let extension = path
        .extension()
        .and_then(|e| e.to_str())?
        .to_ascii_lowercase();
    let id = match extension.as_str() {
        "rs" => LanguageId::Rust,
        "js" | "mjs" | "cjs" | "jsx" => LanguageId::JavaScript,
        "ts" | "mts" | "cts" => LanguageId::TypeScript,
        "tsx" => LanguageId::Tsx,
        "py" | "pyi" | "pyw" => LanguageId::Python,
        "c" | "h" => LanguageId::C,
        "cc" | "cpp" | "cxx" | "c++" | "hpp" | "hh" | "hxx" | "h++" => LanguageId::Cpp,
        "go" => LanguageId::Go,
        "json" | "jsonc" => LanguageId::Json,
        "toml" => LanguageId::Toml,
        "md" | "markdown" | "mdx" => LanguageId::Markdown,
        "sh" | "bash" | "zsh" | "ksh" => LanguageId::Bash,
        "html" | "htm" | "xhtml" => LanguageId::Html,
        "css" => LanguageId::Css,
        "yaml" | "yml" => LanguageId::Yaml,
        "txt" | "text" | "log" => LanguageId::Plain,
        _ => return None,
    };
    Some(id)
}

fn detect_from_shebang(content: &str) -> Option<LanguageId> {
    let first_line = content.lines().next()?.trim_start();
    let rest = first_line.strip_prefix("#!")?.trim();
    if rest.is_empty() {
        return None;
    }
    let tokens: Vec<&str> = rest.split_whitespace().collect();
    if tokens.is_empty() {
        return None;
    }

    let mut index = 0usize;
    if basename(tokens[0]) == "env" {
        index = 1;
        while index < tokens.len() {
            let token = tokens[index];
            if token.starts_with('-') || token.contains('=') {
                index += 1;
                continue;
            }
            break;
        }
    }
    if index >= tokens.len() {
        return None;
    }

    let interpreter = basename(tokens[index]);
    if interpreter == "ts-node" {
        return Some(LanguageId::TypeScript);
    }
    if interpreter == "tsx" {
        return Some(LanguageId::Tsx);
    }
    if interpreter.starts_with("python") {
        return Some(LanguageId::Python);
    }
    if interpreter.starts_with("node")
        || interpreter == "nodejs"
        || interpreter == "deno"
        || interpreter == "bun"
    {
        return Some(LanguageId::JavaScript);
    }
    if matches!(
        interpreter,
        "bash" | "sh" | "zsh" | "ksh" | "dash" | "ash" | "mksh"
    ) {
        return Some(LanguageId::Bash);
    }
    None
}

fn basename(token: &str) -> &str {
    token.rsplit('/').next().unwrap_or(token)
}

fn detect_from_content(content: &str) -> LanguageId {
    if content.is_empty() || content.as_bytes().contains(&0) {
        return LanguageId::Plain;
    }
    let trimmed = content.trim();
    if trimmed.is_empty() {
        return LanguageId::Plain;
    }
    let lower = trimmed.to_ascii_lowercase();

    if lower.starts_with("<!doctype html") || lower.starts_with("<html") {
        return LanguageId::Html;
    }

    let looks_like_json_object = trimmed.starts_with('{') && trimmed.ends_with('}');
    let looks_like_json_array = trimmed.starts_with('[') && trimmed.ends_with(']');
    if (looks_like_json_object || looks_like_json_array)
        && trimmed.contains(':')
        && trimmed.contains('"')
        && !trimmed.contains(';')
        && !trimmed.contains("=>")
        && !trimmed.contains("function")
        && !trimmed.contains("const ")
        && !trimmed.contains("let ")
    {
        return LanguageId::Json;
    }

    for line in content.lines().take(64) {
        let line = line.trim_start();
        if (line.starts_with("fn ")
            || line.starts_with("pub fn ")
            || line.starts_with("async fn ")
            || line.starts_with("pub async fn "))
            && content.contains('{')
        {
            return LanguageId::Rust;
        }
    }

    let mut has_python_definition = false;
    for line in content.lines().take(64) {
        let line = line.trim_start();
        if (line.starts_with("def ")
            || line.starts_with("async def ")
            || line.starts_with("class "))
            && line.ends_with(':')
        {
            has_python_definition = true;
            break;
        }
    }
    if has_python_definition && !content.contains(';') && !content.contains('{') {
        return LanguageId::Python;
    }

    LanguageId::Plain
}
