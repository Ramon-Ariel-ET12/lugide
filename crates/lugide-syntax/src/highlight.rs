use std::cmp::Reverse;
use std::collections::BinaryHeap;

use tree_sitter::{Node, Query, QueryCursor, StreamingIterator};

use crate::language::LanguageId;

/// Semantic highlight category for a byte range.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum HighlightGroup {
    Keyword,
    Function,
    Type,
    String,
    Number,
    Comment,
    Constant,
    Variable,
    Operator,
    Punctuation,
    Property,
    Tag,
    Attribute,
    Escape,
    Error,
}

impl HighlightGroup {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Keyword => "keyword",
            Self::Function => "function",
            Self::Type => "type",
            Self::String => "string",
            Self::Number => "number",
            Self::Comment => "comment",
            Self::Constant => "constant",
            Self::Variable => "variable",
            Self::Operator => "operator",
            Self::Punctuation => "punctuation",
            Self::Property => "property",
            Self::Tag => "tag",
            Self::Attribute => "attribute",
            Self::Escape => "escape",
            Self::Error => "error",
        }
    }

    /// Map a Tree-sitter query capture name (without leading `@`) to a group.
    pub fn from_capture_name(name: &str) -> Option<Self> {
        let name = name.trim().trim_start_matches('@');
        if name.is_empty() {
            return None;
        }
        if name.contains("escape") {
            return Some(Self::Escape);
        }
        if name.starts_with("comment") {
            return Some(Self::Comment);
        }
        if name.starts_with("markup") {
            return Some(match name.split('.').nth(1).unwrap_or("") {
                "heading" => Self::Type,
                "raw" => Self::String,
                "link" => Self::String,
                "list" | "quote" => Self::Keyword,
                "strong" | "italic" => Self::Type,
                "strikethrough" | "underline" => Self::Operator,
                _ => Self::Keyword,
            });
        }
        if name.starts_with("function") || name.starts_with("method") {
            return Some(Self::Function);
        }
        if name.starts_with("constructor") {
            return Some(Self::Type);
        }
        if name.starts_with("type")
            || name.starts_with("class")
            || name.starts_with("struct")
            || name.starts_with("enum")
            || name.starts_with("interface")
            || name.starts_with("namespace")
            || name.starts_with("module")
        {
            return Some(Self::Type);
        }
        if name.starts_with("string")
            || name.starts_with("character")
            || name == "char"
            || name.starts_with("regexp")
        {
            return Some(Self::String);
        }
        if name.starts_with("number")
            || name.starts_with("float")
            || name.starts_with("integer")
            || name
                .split('.')
                .any(|part| matches!(part, "number" | "numeric" | "float" | "integer"))
        {
            return Some(Self::Number);
        }
        if name.starts_with("constant") || name.starts_with("boolean") || name == "null" {
            return Some(Self::Constant);
        }
        if name.starts_with("keyword") {
            return Some(Self::Keyword);
        }
        if name.starts_with("property") || name.starts_with("field") {
            return Some(Self::Property);
        }
        if name.starts_with("tag") {
            return Some(Self::Tag);
        }
        if name.starts_with("attribute") {
            return Some(Self::Attribute);
        }
        if name.starts_with("variable") || name.starts_with("parameter") || name == "label" {
            return Some(Self::Variable);
        }
        if name.starts_with("operator") {
            return Some(Self::Operator);
        }
        if name.starts_with("punctuation")
            || name.starts_with("delimiter")
            || name.starts_with("bracket")
        {
            return Some(Self::Punctuation);
        }
        if name.starts_with("error") || name == "invalid" {
            return Some(Self::Error);
        }
        if name.contains("string") {
            return Some(Self::String);
        }
        if name.contains("comment") {
            return Some(Self::Comment);
        }
        if name.contains("keyword") {
            return Some(Self::Keyword);
        }
        if name.contains("type") {
            return Some(Self::Type);
        }
        if name.contains("function") {
            return Some(Self::Function);
        }
        None
    }

    fn priority(self) -> u16 {
        match self {
            Self::Error => 100,
            Self::Comment => 95,
            Self::Escape => 94,
            Self::String => 90,
            Self::Function => 88,
            Self::Type => 86,
            Self::Property => 84,
            Self::Attribute => 84,
            Self::Tag => 82,
            Self::Constant => 78,
            Self::Keyword => 76,
            Self::Number => 74,
            Self::Variable => 40,
            Self::Operator => 30,
            Self::Punctuation => 20,
        }
    }
}

/// A highlighted byte range. Spans are sorted by `start_byte` and
/// non-overlapping; both offsets are valid UTF-8 boundaries.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HighlightSpan {
    pub start_byte: usize,
    pub end_byte: usize,
    pub group: HighlightGroup,
}

impl HighlightSpan {
    pub fn len(&self) -> usize {
        self.end_byte.saturating_sub(self.start_byte)
    }

    pub fn is_empty(&self) -> bool {
        self.start_byte >= self.end_byte
    }

    pub fn text<'a>(&self, source: &'a str) -> Option<&'a str> {
        source.get(self.start_byte..self.end_byte)
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Candidate {
    start: usize,
    end: usize,
    group: HighlightGroup,
    priority: u16,
}

pub(crate) fn collect_query_candidates(
    language: LanguageId,
    query: &Query,
    root: Node<'_>,
    source: &str,
    out: &mut Vec<Candidate>,
) {
    let mut cursor = QueryCursor::new();
    let mut matches = cursor.matches(query, root, source.as_bytes());
    let capture_names = query.capture_names();

    while let Some(query_match) = matches.next() {
        for capture in query_match.captures.iter() {
            let Some(name) = capture_names.get(capture.index as usize).copied() else {
                continue;
            };
            let Some(group) = HighlightGroup::from_capture_name(name) else {
                continue;
            };
            let node = capture.node;
            if language == LanguageId::Toml
                && matches!(
                    node.kind(),
                    "pair" | "bare_key" | "quoted_key" | "dotted_key"
                )
            {
                // The bundled TOML query captures keys/pairs broadly as type,
                // string, or property. The AST fallback classifies table
                // headers as Type and pair keys as Property precisely without
                // letting a pair-wide capture cover its value tokens.
                continue;
            }
            let range = node.byte_range();
            if range.start >= range.end {
                continue;
            }
            out.push(Candidate {
                start: range.start,
                end: range.end,
                group,
                priority: 1000 + group.priority(),
            });
        }
    }
}

pub(crate) fn collect_fallback_candidates(
    language: LanguageId,
    root: Node<'_>,
    source: &str,
    out: &mut Vec<Candidate>,
) {
    let mut stack = vec![root];
    while let Some(node) = stack.pop() {
        if node.is_missing() {
            continue;
        }
        let range = node.byte_range();
        if range.start >= range.end {
            continue;
        }

        if node.is_error() && node.child_count() == 0 {
            push_fallback(out, range, HighlightGroup::Error);
            continue;
        }

        if let Some(group) = classify_whole_node(language, node, source) {
            push_fallback(out, range, group);
            continue;
        }

        if node.child_count() == 0 {
            if let Some(group) = classify_leaf_node(language, node, source) {
                push_fallback(out, range, group);
            }
            continue;
        }

        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }
}

fn push_fallback(out: &mut Vec<Candidate>, range: std::ops::Range<usize>, group: HighlightGroup) {
    if range.start >= range.end {
        return;
    }
    out.push(Candidate {
        start: range.start,
        end: range.end,
        group,
        priority: group.priority(),
    });
}

fn classify_whole_node(
    language: LanguageId,
    node: Node<'_>,
    source: &str,
) -> Option<HighlightGroup> {
    let kind = node.kind();
    source.get(node.byte_range())?;
    if kind == "ERROR" {
        return if node.child_count() == 0 {
            Some(HighlightGroup::Error)
        } else {
            None
        };
    }
    if is_under_pair_key(node) && is_key_like(kind) && !kind.contains("table") {
        return Some(HighlightGroup::Property);
    }
    if kind.contains("comment") {
        return Some(HighlightGroup::Comment);
    }
    if kind.contains("escape") {
        return Some(HighlightGroup::Escape);
    }
    if is_string_like(kind) {
        if is_under_pair_key(node) {
            return Some(HighlightGroup::Property);
        }
        return Some(HighlightGroup::String);
    }
    if is_number_like(kind) {
        if is_under_pair_key(node) {
            return Some(HighlightGroup::Property);
        }
        return Some(HighlightGroup::Number);
    }
    if is_constant_like(kind) {
        if is_under_pair_key(node) {
            return Some(HighlightGroup::Property);
        }
        return Some(HighlightGroup::Constant);
    }
    if language == LanguageId::Toml
        && (kind.contains("date") || kind == "time" || kind == "local_time")
    {
        return Some(HighlightGroup::Number);
    }
    None
}

fn classify_leaf_node(
    language: LanguageId,
    node: Node<'_>,
    source: &str,
) -> Option<HighlightGroup> {
    let range = node.byte_range();
    let text = source.get(range)?;
    if text.trim().is_empty() {
        return None;
    }
    let kind = node.kind();
    let parent = node.parent();
    let parent_kind = parent.map(|p| p.kind()).unwrap_or("");
    let field = parent.and_then(|p| field_name_of_child(&p, node));

    if !node.is_named() {
        return classify_anonymous_leaf(language, kind, text, parent_kind);
    }

    if is_constant_text(text) {
        return Some(HighlightGroup::Constant);
    }

    if parent_kind.contains("jsx_attribute") {
        return Some(HighlightGroup::Attribute);
    }
    if parent_kind.contains("jsx")
        && (parent_kind.contains("element") || parent_kind.contains("opening_tag"))
    {
        return Some(HighlightGroup::Tag);
    }

    if kind.contains("type_identifier")
        || kind == "predefined_type"
        || kind == "primitive_type"
        || kind == "builtin_type"
        || kind == "namespace_identifier"
        || kind == "lifetime"
    {
        return Some(HighlightGroup::Type);
    }

    if language == LanguageId::Css {
        match kind {
            "tag_name" => return Some(HighlightGroup::Tag),
            "class_name" | "id_name" => return Some(HighlightGroup::Attribute),
            "property_name" => return Some(HighlightGroup::Property),
            "color_value" | "integer_value" | "float_value" => return Some(HighlightGroup::Number),
            "unit" | "at_keyword" | "important" => return Some(HighlightGroup::Keyword),
            "string_value" => return Some(HighlightGroup::String),
            _ => {}
        }
    }

    if language == LanguageId::Html {
        match kind {
            "tag_name" => return Some(HighlightGroup::Tag),
            "attribute_name" => return Some(HighlightGroup::Attribute),
            "doctype" => return Some(HighlightGroup::Keyword),
            "entity" => return Some(HighlightGroup::Constant),
            "quoted_attribute_value" | "attribute_value" => return Some(HighlightGroup::String),
            "text" => return None,
            _ => {}
        }
    }

    if language == LanguageId::Markdown {
        if kind.contains("heading") {
            return Some(HighlightGroup::Type);
        }
        if kind == "inline" {
            return if parent_kind.contains("heading") {
                Some(HighlightGroup::Type)
            } else {
                Some(HighlightGroup::Variable)
            };
        }
        if kind == "info_string" || kind == "language" {
            return Some(HighlightGroup::Type);
        }
        if kind == "link_destination" || kind == "link_title" {
            return Some(HighlightGroup::String);
        }
        if kind == "link_label" {
            return Some(HighlightGroup::Variable);
        }
        if kind.contains("marker") || kind == "block_continuation" || kind.contains("delimiter") {
            return Some(HighlightGroup::Punctuation);
        }
        if kind == "thematic_break" {
            return Some(HighlightGroup::Operator);
        }
        if kind == "code_fence_content" || kind == "html_block" {
            return Some(HighlightGroup::String);
        }
    }

    if language == LanguageId::Bash {
        match kind {
            "variable_name" => return Some(HighlightGroup::Variable),
            "command_name" => return Some(HighlightGroup::Function),
            "word" => {
                return if parent_kind == "command_name" || parent_kind.contains("function") {
                    Some(HighlightGroup::Function)
                } else {
                    Some(HighlightGroup::Variable)
                };
            }
            "test_operator" => return Some(HighlightGroup::Operator),
            _ => {}
        }
    }

    if language == LanguageId::Yaml {
        match kind {
            "anchor" | "alias" | "anchor_name" | "alias_name" => {
                return Some(HighlightGroup::Variable)
            }
            "tag" => return Some(HighlightGroup::Type),
            "document_marker" | "directive" | "yaml_directive" | "tag_directive"
            | "reserved_directive" => return Some(HighlightGroup::Keyword),
            "block_scalar_indicator" => return Some(HighlightGroup::Punctuation),
            _ => {}
        }
    }

    if language == LanguageId::Toml && (kind == "bare_key" || kind == "quoted_key") {
        let parent_in_table = parent_kind.contains("table");
        let grandparent_in_table = parent
            .and_then(|p| p.parent())
            .map(|gp| gp.kind().contains("table"))
            .unwrap_or(false);
        if parent_in_table || grandparent_in_table {
            return Some(HighlightGroup::Type);
        }
        return Some(HighlightGroup::Property);
    }

    if is_keyword(language, text) {
        return Some(HighlightGroup::Keyword);
    }

    if field == Some("name") {
        if parent_kind.contains("function")
            || parent_kind.contains("method")
            || parent_kind.contains("macro")
        {
            return Some(HighlightGroup::Function);
        }
        if parent_kind.contains("class")
            || parent_kind.contains("struct")
            || parent_kind.contains("enum")
            || parent_kind.contains("interface")
            || parent_kind.contains("trait")
            || parent_kind.contains("type")
            || parent_kind.contains("union")
            || parent_kind.contains("impl")
            || parent_kind.contains("namespace")
            || parent_kind.contains("package")
            || parent_kind.contains("table")
        {
            return Some(HighlightGroup::Type);
        }
    }
    if (field == Some("function") || field == Some("callee")) && parent_kind.contains("call") {
        return Some(HighlightGroup::Function);
    }
    if field == Some("type") {
        return Some(HighlightGroup::Type);
    }
    if field == Some("property") || field == Some("field") {
        return Some(HighlightGroup::Property);
    }

    if kind == "property_identifier"
        || kind == "field_identifier"
        || kind == "property_name"
        || kind == "field_name"
        || kind == "shorthand_property_identifier"
        || kind == "shorthand_property_identifier_pattern"
    {
        return Some(HighlightGroup::Property);
    }
    if (parent_kind == "command_name" || parent_kind.contains("function_declarator"))
        && (kind.contains("identifier") || kind == "word" || kind == "operator_name")
    {
        return Some(HighlightGroup::Function);
    }
    if parent_kind == "function_definition" && (kind == "word" || kind == "identifier") {
        return Some(HighlightGroup::Function);
    }

    if kind == "tag_name" {
        return Some(HighlightGroup::Tag);
    }
    if kind == "attribute_name" {
        return Some(HighlightGroup::Attribute);
    }
    if kind == "doctype" {
        return Some(HighlightGroup::Keyword);
    }
    if kind == "entity" {
        return Some(HighlightGroup::Constant);
    }

    if kind.contains("identifier")
        || kind == "variable_name"
        || kind == "word"
        || kind == "identifier_constant"
    {
        if kind == "word" && parent_kind == "command_name" {
            return Some(HighlightGroup::Function);
        }
        if looks_like_constant(text) {
            return Some(HighlightGroup::Constant);
        }
        return Some(HighlightGroup::Variable);
    }
    if kind == "constant" {
        return Some(HighlightGroup::Constant);
    }
    if kind == "label" {
        return Some(HighlightGroup::Variable);
    }

    match language {
        LanguageId::Css => match kind {
            "class_name" | "id_name" => Some(HighlightGroup::Attribute),
            _ => None,
        },
        LanguageId::Toml if kind.contains("key") => Some(HighlightGroup::Property),
        _ => None,
    }
}

fn classify_anonymous_leaf(
    language: LanguageId,
    kind: &str,
    text: &str,
    parent_kind: &str,
) -> Option<HighlightGroup> {
    if language == LanguageId::Html && matches!(text, "<" | ">" | "</" | "/>" | "=") {
        return Some(HighlightGroup::Punctuation);
    }
    if kind.contains("jsx") && matches!(text, "<" | ">" | "</" | "/>" | "=") {
        return Some(HighlightGroup::Punctuation);
    }
    if language == LanguageId::Markdown
        && matches!(text, ">" | "-" | "+" | "*" | "```" | "~~~" | "---")
    {
        return Some(HighlightGroup::Punctuation);
    }
    if language == LanguageId::Yaml && matches!(text, "-" | "?" | ":") {
        return Some(HighlightGroup::Punctuation);
    }
    if matches!(language, LanguageId::C | LanguageId::Cpp)
        && parent_kind.contains("preproc")
        && text.chars().any(|c| c.is_ascii_alphabetic())
    {
        return Some(HighlightGroup::Keyword);
    }
    if is_constant_text(text) {
        return Some(HighlightGroup::Constant);
    }
    if is_keyword(language, text) {
        return Some(HighlightGroup::Keyword);
    }
    if is_punctuation_token(text) {
        return Some(HighlightGroup::Punctuation);
    }
    if is_operator_token(text) {
        return Some(HighlightGroup::Operator);
    }
    None
}

fn is_key_like(kind: &str) -> bool {
    kind.contains("key")
        || kind.contains("scalar")
        || kind.contains("string")
        || kind.contains("number")
        || kind.contains("integer")
        || kind.contains("float")
        || kind.contains("boolean")
        || kind.contains("null")
}

fn is_string_like(kind: &str) -> bool {
    kind.contains("string")
        || kind.contains("char_literal")
        || kind.contains("character_literal")
        || kind == "character"
        || kind.contains("heredoc_body")
        || kind.contains("quote_scalar")
        || kind == "block_scalar"
        || kind == "plain_scalar"
        || kind == "code_fence_content"
        || kind == "html_block"
        || kind == "quoted_attribute_value"
        || kind == "attribute_value"
        || kind == "regex"
        || kind.contains("regex_pattern")
}

fn is_number_like(kind: &str) -> bool {
    kind.contains("number")
        || kind.contains("integer")
        || kind.contains("float")
        || kind.contains("int_literal")
        || kind.contains("numeric")
        || kind.contains("decimal")
}

fn is_constant_like(kind: &str) -> bool {
    matches!(
        kind,
        "true"
            | "false"
            | "null"
            | "nil"
            | "undefined"
            | "boolean"
            | "boolean_literal"
            | "boolean_scalar"
            | "null_scalar"
            | "null_literal"
            | "none"
            | "none_literal"
            | "boolean_value"
    )
}

fn is_constant_text(text: &str) -> bool {
    matches!(
        text,
        "true"
            | "false"
            | "null"
            | "nil"
            | "None"
            | "True"
            | "False"
            | "undefined"
            | "NULL"
            | "NaN"
            | "Infinity"
            | "nan"
            | "inf"
    )
}

fn is_keyword(language: LanguageId, text: &str) -> bool {
    if is_constant_text(text) {
        return false;
    }
    match language {
        LanguageId::Rust => matches!(
            text,
            "fn" | "let"
                | "mut"
                | "pub"
                | "struct"
                | "enum"
                | "impl"
                | "trait"
                | "use"
                | "mod"
                | "match"
                | "if"
                | "else"
                | "for"
                | "while"
                | "loop"
                | "return"
                | "break"
                | "continue"
                | "async"
                | "await"
                | "move"
                | "const"
                | "static"
                | "ref"
                | "self"
                | "Self"
                | "super"
                | "crate"
                | "where"
                | "type"
                | "unsafe"
                | "extern"
                | "dyn"
                | "in"
                | "as"
                | "macro_rules"
                | "union"
                | "yield"
                | "default"
                | "auto"
                | "box"
                | "try"
        ),
        LanguageId::JavaScript | LanguageId::TypeScript | LanguageId::Tsx => matches!(
            text,
            "function"
                | "const"
                | "let"
                | "var"
                | "return"
                | "if"
                | "else"
                | "for"
                | "while"
                | "do"
                | "switch"
                | "case"
                | "default"
                | "break"
                | "continue"
                | "new"
                | "delete"
                | "typeof"
                | "instanceof"
                | "in"
                | "of"
                | "this"
                | "super"
                | "class"
                | "extends"
                | "import"
                | "export"
                | "from"
                | "as"
                | "async"
                | "await"
                | "yield"
                | "try"
                | "catch"
                | "finally"
                | "throw"
                | "void"
                | "static"
                | "get"
                | "set"
                | "interface"
                | "type"
                | "enum"
                | "implements"
                | "declare"
                | "namespace"
                | "module"
                | "public"
                | "private"
                | "protected"
                | "readonly"
                | "abstract"
                | "keyof"
                | "infer"
                | "is"
                | "asserts"
                | "satisfies"
                | "override"
                | "any"
                | "number"
                | "string"
                | "boolean"
                | "never"
                | "unknown"
                | "object"
                | "symbol"
                | "bigint"
        ),
        LanguageId::Python => matches!(
            text,
            "def"
                | "class"
                | "return"
                | "if"
                | "elif"
                | "else"
                | "for"
                | "while"
                | "break"
                | "continue"
                | "pass"
                | "import"
                | "from"
                | "as"
                | "with"
                | "yield"
                | "lambda"
                | "try"
                | "except"
                | "finally"
                | "raise"
                | "assert"
                | "global"
                | "nonlocal"
                | "del"
                | "in"
                | "is"
                | "not"
                | "and"
                | "or"
                | "async"
                | "await"
                | "match"
                | "case"
        ),
        LanguageId::C => matches!(
            text,
            "auto"
                | "break"
                | "case"
                | "char"
                | "const"
                | "continue"
                | "default"
                | "do"
                | "double"
                | "else"
                | "enum"
                | "extern"
                | "float"
                | "for"
                | "goto"
                | "if"
                | "inline"
                | "int"
                | "long"
                | "register"
                | "restrict"
                | "return"
                | "short"
                | "signed"
                | "sizeof"
                | "static"
                | "struct"
                | "switch"
                | "typedef"
                | "union"
                | "unsigned"
                | "void"
                | "volatile"
                | "while"
                | "_Bool"
                | "bool"
                | "include"
                | "define"
                | "ifdef"
                | "ifndef"
                | "endif"
                | "pragma"
                | "undef"
        ),
        LanguageId::Cpp => matches!(
            text,
            "auto"
                | "break"
                | "case"
                | "char"
                | "const"
                | "continue"
                | "default"
                | "do"
                | "double"
                | "else"
                | "enum"
                | "extern"
                | "float"
                | "for"
                | "goto"
                | "if"
                | "inline"
                | "int"
                | "long"
                | "register"
                | "restrict"
                | "return"
                | "short"
                | "signed"
                | "sizeof"
                | "static"
                | "struct"
                | "switch"
                | "typedef"
                | "union"
                | "unsigned"
                | "void"
                | "volatile"
                | "while"
                | "bool"
                | "class"
                | "public"
                | "private"
                | "protected"
                | "virtual"
                | "override"
                | "final"
                | "namespace"
                | "using"
                | "template"
                | "typename"
                | "new"
                | "delete"
                | "this"
                | "throw"
                | "try"
                | "catch"
                | "constexpr"
                | "consteval"
                | "constinit"
                | "decltype"
                | "noexcept"
                | "nullptr"
                | "operator"
                | "friend"
                | "mutable"
                | "explicit"
                | "static_cast"
                | "dynamic_cast"
                | "reinterpret_cast"
                | "const_cast"
                | "static_assert"
                | "thread_local"
                | "co_await"
                | "co_return"
                | "co_yield"
                | "concept"
                | "requires"
                | "include"
                | "define"
                | "ifdef"
                | "ifndef"
                | "endif"
                | "pragma"
                | "undef"
        ),
        LanguageId::Go => matches!(
            text,
            "break"
                | "case"
                | "chan"
                | "const"
                | "continue"
                | "default"
                | "defer"
                | "else"
                | "fallthrough"
                | "for"
                | "func"
                | "go"
                | "goto"
                | "if"
                | "import"
                | "interface"
                | "map"
                | "package"
                | "range"
                | "return"
                | "select"
                | "struct"
                | "switch"
                | "type"
                | "var"
        ),
        LanguageId::Bash => matches!(
            text,
            "if" | "then"
                | "else"
                | "elif"
                | "fi"
                | "for"
                | "in"
                | "do"
                | "done"
                | "while"
                | "until"
                | "case"
                | "esac"
                | "function"
                | "select"
                | "time"
                | "coproc"
                | "return"
                | "exit"
                | "break"
                | "continue"
                | "local"
                | "export"
                | "readonly"
                | "declare"
                | "typeset"
                | "unset"
                | "shift"
                | "source"
                | "alias"
                | "unalias"
                | "eval"
                | "exec"
                | "trap"
                | "set"
                | "test"
        ),
        LanguageId::Html => matches!(text, "doctype" | "DOCTYPE"),
        LanguageId::Json
        | LanguageId::Toml
        | LanguageId::Markdown
        | LanguageId::Css
        | LanguageId::Yaml
        | LanguageId::Plain => false,
    }
}

fn is_punctuation_token(text: &str) -> bool {
    !text.is_empty()
        && text.chars().all(|c| {
            matches!(
                c,
                '(' | ')' | '{' | '}' | '[' | ']' | ';' | ',' | '.' | ':' | '#' | '@' | '$' | '`'
            )
        })
}

fn is_operator_token(text: &str) -> bool {
    if text.is_empty() {
        return false;
    }
    if matches!(
        text,
        "->" | "=>"
            | "::"
            | ".."
            | "..="
            | "..."
            | "&&"
            | "||"
            | "=="
            | "!="
            | "<="
            | ">="
            | "+="
            | "-="
            | "*="
            | "/="
            | "%="
            | "??"
            | "?."
            | "**"
            | "//"
            | "%%"
    ) {
        return true;
    }
    text.chars().all(|c| {
        matches!(
            c,
            '+' | '-' | '*' | '/' | '%' | '=' | '!' | '&' | '|' | '^' | '~' | '<' | '>' | '?'
        )
    })
}

fn looks_like_constant(text: &str) -> bool {
    text.len() > 1
        && text.chars().any(|c| c.is_ascii_uppercase())
        && text
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
}

fn field_name_of_child(parent: &Node<'_>, child: Node<'_>) -> Option<&'static str> {
    for index in 0..parent.child_count() {
        if let Some(candidate) = parent.child(index) {
            if candidate.id() == child.id() {
                return parent.field_name_for_child(index as u32);
            }
        }
    }
    None
}

fn is_first_named_child(parent: &Node<'_>, child: Node<'_>) -> bool {
    for index in 0..parent.child_count() {
        if let Some(candidate) = parent.child(index) {
            if candidate.is_named() {
                return candidate.id() == child.id();
            }
        }
    }
    false
}

fn is_pair_kind(kind: &str) -> bool {
    kind == "pair" || kind.contains("mapping_pair")
}

fn is_under_pair_key(node: Node<'_>) -> bool {
    let mut child = node;
    for _ in 0..4 {
        let Some(parent) = child.parent() else {
            return false;
        };
        if is_pair_kind(parent.kind()) {
            if let Some(field) = field_name_of_child(&parent, child) {
                if field == "key" {
                    return true;
                }
                if field == "value" {
                    return false;
                }
            }
            return is_first_named_child(&parent, child);
        }
        child = parent;
    }
    false
}

pub(crate) fn normalize_candidates(
    mut candidates: Vec<Candidate>,
    source: &str,
) -> Vec<HighlightSpan> {
    let len = source.len();
    candidates.retain(|candidate| {
        candidate.start < candidate.end
            && candidate.end <= len
            && source.is_char_boundary(candidate.start)
            && source.is_char_boundary(candidate.end)
    });
    if candidates.is_empty() {
        return Vec::new();
    }
    candidates.sort_by_key(|candidate| candidate.start);

    let mut boundaries: Vec<usize> = Vec::with_capacity(candidates.len() * 2);
    for candidate in &candidates {
        boundaries.push(candidate.start);
        boundaries.push(candidate.end);
    }
    boundaries.sort_unstable();
    boundaries.dedup();

    // Heap ordering: more specific (shorter) spans first, then higher
    // semantic/query priority. The last tuple element carries the span end.
    let mut heap: BinaryHeap<(Reverse<usize>, u16, HighlightGroup, usize)> = BinaryHeap::new();
    let mut next_candidate = 0usize;
    let mut spans: Vec<HighlightSpan> = Vec::new();

    for window in boundaries.windows(2) {
        let pos = window[0];
        let next = window[1];

        while next_candidate < candidates.len() && candidates[next_candidate].start <= pos {
            let candidate = candidates[next_candidate];
            if candidate.end > pos {
                heap.push((
                    Reverse(candidate.end.saturating_sub(candidate.start)),
                    candidate.priority,
                    candidate.group,
                    candidate.end,
                ));
            }
            next_candidate += 1;
        }
        while let Some(&(_, _, _, end)) = heap.peek() {
            if end <= pos {
                heap.pop();
            } else {
                break;
            }
        }
        if pos >= next {
            continue;
        }
        if let Some(&(_, _, group, end)) = heap.peek() {
            let segment_end = next.min(end);
            if segment_end > pos {
                if let Some(last) = spans.last_mut() {
                    if last.end_byte == pos && last.group == group {
                        last.end_byte = segment_end;
                    } else {
                        spans.push(HighlightSpan {
                            start_byte: pos,
                            end_byte: segment_end,
                            group,
                        });
                    }
                } else {
                    spans.push(HighlightSpan {
                        start_byte: pos,
                        end_byte: segment_end,
                        group,
                    });
                }
            }
        }
    }

    spans
}
