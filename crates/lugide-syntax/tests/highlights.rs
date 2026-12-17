use std::collections::HashSet;

use lugide_syntax::{DocumentSyntax, HighlightGroup, HighlightSpan, LanguageId};

fn collect(language: LanguageId, source: &str) -> (HashSet<HighlightGroup>, Vec<HighlightSpan>) {
    let mut document = DocumentSyntax::new(language);
    document.parse(source);
    let groups = document
        .highlights()
        .iter()
        .map(|span| span.group)
        .collect();
    (groups, document.highlights().to_vec())
}

fn assert_groups(language: LanguageId, source: &str, expected: &[HighlightGroup]) {
    let (groups, spans) = collect(language, source);
    assert!(
        !spans.is_empty(),
        "expected highlights for {:?}: {source:?}",
        language
    );
    for group in expected {
        assert!(
            groups.contains(group),
            "missing expected group {group:?} for {:?}; found {:?}\nspans: {:?}",
            language,
            groups,
            spans
        );
    }
}

fn assert_span_invariants(source: &str, spans: &[HighlightSpan]) {
    let mut previous_end = 0usize;
    for span in spans {
        assert!(
            span.start_byte < span.end_byte,
            "zero-length span: {span:?}"
        );
        assert!(
            span.end_byte <= source.len(),
            "span out of bounds: {span:?}"
        );
        assert!(
            source.is_char_boundary(span.start_byte),
            "start not UTF-8 boundary: {span:?}"
        );
        assert!(
            source.is_char_boundary(span.end_byte),
            "end not UTF-8 boundary: {span:?}"
        );
        assert!(
            span.start_byte >= previous_end,
            "spans overlap or are unsorted: previous_end={previous_end}, span={span:?}"
        );
        previous_end = span.end_byte;
        assert!(span.text(source).is_some());
    }
}

#[test]
fn rust_highlights_keywords_comments_strings_numbers_functions() {
    let source = "// comment\nfn main() {\n    let message = \"hello\";\n    let count = 42;\n    let sum = count + 1;\n}\n";
    assert_groups(
        LanguageId::Rust,
        source,
        &[
            HighlightGroup::Keyword,
            HighlightGroup::Comment,
            HighlightGroup::String,
            HighlightGroup::Number,
            HighlightGroup::Function,
            HighlightGroup::Variable,
            HighlightGroup::Operator,
            HighlightGroup::Punctuation,
        ],
    );
    let mut document = DocumentSyntax::new(LanguageId::Rust);
    document.parse(source);
    assert_span_invariants(source, document.highlights());
}

#[test]
fn javascript_highlights() {
    let source =
        "// comment\nfunction greet(name) {\n  const count = 42;\n  return \"hello \" + name;\n}\n";
    assert_groups(
        LanguageId::JavaScript,
        source,
        &[
            HighlightGroup::Keyword,
            HighlightGroup::Comment,
            HighlightGroup::Function,
            HighlightGroup::String,
            HighlightGroup::Number,
            HighlightGroup::Variable,
            HighlightGroup::Operator,
            HighlightGroup::Punctuation,
        ],
    );
}

#[test]
fn typescript_highlights() {
    let source = "// comment\ninterface User {\n  name: string;\n}\nfunction greet(user: User): number {\n  const count = 42;\n  const greeting = \"hello\";\n  return count;\n}\n";
    assert_groups(
        LanguageId::TypeScript,
        source,
        &[
            HighlightGroup::Keyword,
            HighlightGroup::Comment,
            HighlightGroup::Type,
            HighlightGroup::Function,
            HighlightGroup::String,
            HighlightGroup::Number,
            HighlightGroup::Punctuation,
        ],
    );
}

#[test]
fn tsx_highlights() {
    let source = "// comment\nexport function App() {\n  const label = \"hello\";\n  return <div className=\"box\">{42}</div>;\n}\n";
    assert_groups(
        LanguageId::Tsx,
        source,
        &[
            HighlightGroup::Keyword,
            HighlightGroup::Comment,
            HighlightGroup::Function,
            HighlightGroup::String,
            HighlightGroup::Number,
            HighlightGroup::Tag,
        ],
    );
}

#[test]
fn python_highlights() {
    let source = "# comment\ndef greet(name):\n    count = 42\n    message = \"hello\"\n    return message + name\n";
    assert_groups(
        LanguageId::Python,
        source,
        &[
            HighlightGroup::Comment,
            HighlightGroup::Keyword,
            HighlightGroup::Function,
            HighlightGroup::String,
            HighlightGroup::Number,
            HighlightGroup::Variable,
            HighlightGroup::Operator,
            HighlightGroup::Punctuation,
        ],
    );
}

#[test]
fn c_highlights() {
    let source = "/* block comment */\nint add(int a, int b) {\n    // line\n    const char *msg = \"hello\";\n    return a + b + 42;\n}\n";
    assert_groups(
        LanguageId::C,
        source,
        &[
            HighlightGroup::Comment,
            HighlightGroup::Type,
            HighlightGroup::Function,
            HighlightGroup::Keyword,
            HighlightGroup::String,
            HighlightGroup::Number,
            HighlightGroup::Operator,
            HighlightGroup::Punctuation,
        ],
    );
}

#[test]
fn cpp_highlights() {
    let source = "#include <iostream>\n// comment\nclass Greeter {\npublic:\n    int value() const {\n        return 42;\n    }\n    std::string name = \"hello\";\n};\n";
    assert_groups(
        LanguageId::Cpp,
        source,
        &[
            HighlightGroup::Comment,
            HighlightGroup::Keyword,
            HighlightGroup::Type,
            HighlightGroup::Function,
            HighlightGroup::String,
            HighlightGroup::Number,
            HighlightGroup::Punctuation,
        ],
    );
}

#[test]
fn go_highlights() {
    let source =
        "// comment\npackage main\n\nfunc add(a int, b int) int {\n    return a + b + 42\n}\n";
    assert_groups(
        LanguageId::Go,
        source,
        &[
            HighlightGroup::Comment,
            HighlightGroup::Keyword,
            HighlightGroup::Function,
            HighlightGroup::Type,
            HighlightGroup::Number,
            HighlightGroup::Operator,
            HighlightGroup::Punctuation,
        ],
    );
}

#[test]
fn json_highlights() {
    let source = "{\n  \"name\": \"lugide\",\n  \"count\": 42,\n  \"enabled\": true,\n  \"items\": [\"a\", \"b\"]\n}\n";
    assert_groups(
        LanguageId::Json,
        source,
        &[
            HighlightGroup::Property,
            HighlightGroup::String,
            HighlightGroup::Number,
            HighlightGroup::Constant,
            HighlightGroup::Punctuation,
        ],
    );
}

#[test]
fn toml_highlights() {
    let source =
        "# comment\ntitle = \"lugide\"\ncount = 42\nenabled = true\n[section]\nkey = \"value\"\n";
    assert_groups(
        LanguageId::Toml,
        source,
        &[
            HighlightGroup::Comment,
            HighlightGroup::Property,
            HighlightGroup::String,
            HighlightGroup::Number,
            HighlightGroup::Constant,
            HighlightGroup::Type,
            HighlightGroup::Punctuation,
        ],
    );
}

#[test]
fn markdown_highlights() {
    let source =
        "# Heading\n\nSome paragraph text.\n\n```rust\nfn main() {}\n```\n\n> quoted\n\n- item\n";
    assert_groups(
        LanguageId::Markdown,
        source,
        &[
            HighlightGroup::Type,
            HighlightGroup::String,
            HighlightGroup::Punctuation,
        ],
    );
    let mut document = DocumentSyntax::new(LanguageId::Markdown);
    document.parse(source);
    assert_span_invariants(source, document.highlights());
}

#[test]
fn bash_highlights() {
    let source = "#!/usr/bin/env bash\n# comment\ngreet() {\n  local name=\"world\"\n  echo \"hello $name\" 42\n}\ngreet\nif [ -n \"$name\" ]; then\n  echo ok\nfi\n";
    assert_groups(
        LanguageId::Bash,
        source,
        &[
            HighlightGroup::Comment,
            HighlightGroup::Keyword,
            HighlightGroup::Function,
            HighlightGroup::String,
            HighlightGroup::Number,
            HighlightGroup::Variable,
            HighlightGroup::Punctuation,
        ],
    );
}

#[test]
fn html_highlights() {
    let source = "<!DOCTYPE html>\n<!-- comment -->\n<div class=\"box\">\n  <p id=\"main\">Hello</p>\n</div>\n";
    assert_groups(
        LanguageId::Html,
        source,
        &[
            HighlightGroup::Tag,
            HighlightGroup::Attribute,
            HighlightGroup::String,
            HighlightGroup::Comment,
            HighlightGroup::Punctuation,
            HighlightGroup::Keyword,
        ],
    );
}

#[test]
fn css_highlights() {
    let source =
        "/* comment */\nbody {\n  color: #ff0000;\n  margin: 10px 20px;\n  content: \"hi\";\n}\n";
    assert_groups(
        LanguageId::Css,
        source,
        &[
            HighlightGroup::Comment,
            HighlightGroup::Tag,
            HighlightGroup::Property,
            HighlightGroup::Number,
            HighlightGroup::String,
            HighlightGroup::Punctuation,
        ],
    );
}

#[test]
fn yaml_highlights() {
    let source =
        "# comment\nname: \"lugide\"\nversion: 1\nenabled: true\nitems:\n  - one\n  - two\n";
    assert_groups(
        LanguageId::Yaml,
        source,
        &[
            HighlightGroup::Comment,
            HighlightGroup::Property,
            HighlightGroup::String,
            HighlightGroup::Number,
            HighlightGroup::Constant,
        ],
    );
}

#[test]
fn capture_names_map_to_groups() {
    assert_eq!(
        HighlightGroup::from_capture_name("keyword.function"),
        Some(HighlightGroup::Keyword)
    );
    assert_eq!(
        HighlightGroup::from_capture_name("function.method"),
        Some(HighlightGroup::Function)
    );
    assert_eq!(
        HighlightGroup::from_capture_name("type.builtin"),
        Some(HighlightGroup::Type)
    );
    assert_eq!(
        HighlightGroup::from_capture_name("string.escape"),
        Some(HighlightGroup::Escape)
    );
    assert_eq!(
        HighlightGroup::from_capture_name("@property"),
        Some(HighlightGroup::Property)
    );
    assert_eq!(
        HighlightGroup::from_capture_name("punctuation.bracket"),
        Some(HighlightGroup::Punctuation)
    );
    assert_eq!(
        HighlightGroup::from_capture_name("markup.heading.1"),
        Some(HighlightGroup::Type)
    );
    assert_eq!(
        HighlightGroup::from_capture_name("markup.raw"),
        Some(HighlightGroup::String)
    );
    assert_eq!(HighlightGroup::from_capture_name("unknown-capture"), None);
}

#[test]
fn plain_language_has_no_highlights_or_folds() {
    let source = "fn main() {\n    let x = 1;\n}\n";
    let mut document = DocumentSyntax::new(LanguageId::Plain);
    document.parse(source);
    assert!(document.highlights().is_empty());
    assert!(document.folds().is_empty());
    assert!(!document.has_parse_error());
    assert!(document.root_node().is_none());
    assert_eq!(document.language(), LanguageId::Plain);
}
