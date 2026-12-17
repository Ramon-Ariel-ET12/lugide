use lugide_syntax::{replace_range, DocumentSyntax, HighlightGroup, LanguageId, SyntaxEdit};

fn highlighted_text<'a>(
    document: &DocumentSyntax,
    source: &'a str,
    group: HighlightGroup,
) -> Vec<&'a str> {
    document
        .highlights()
        .iter()
        .filter(|span| span.group == group)
        .filter_map(|span| span.text(source))
        .collect()
}

fn assert_valid_spans(source: &str, document: &DocumentSyntax) {
    let mut previous_end = 0usize;
    for span in document.highlights() {
        assert!(span.start_byte < span.end_byte);
        assert!(span.end_byte <= source.len());
        assert!(source.is_char_boundary(span.start_byte));
        assert!(source.is_char_boundary(span.end_byte));
        assert!(span.start_byte >= previous_end);
        previous_end = span.end_byte;
    }
}

#[test]
fn syntax_edit_from_text_offsets() {
    let source = "fn main() {\n    let x = 1;\n}\n";
    let start = source.find('1').unwrap();
    let edit = SyntaxEdit::from_text_change(source, start, start + 1, "42");
    assert_eq!(edit.start_byte, start);
    assert_eq!(edit.old_end_byte, start + 1);
    assert_eq!(edit.new_end_byte, start + 2);
    assert_eq!(edit.start_position, (1, 12));
    assert_eq!(edit.old_end_position, (1, 13));
    assert_eq!(edit.new_end_position, (1, 14));

    let input_edit = edit.to_input_edit();
    assert_eq!(input_edit.start_byte, start);
    assert_eq!(input_edit.new_end_byte, start + 2);
    assert_eq!(input_edit.start_position.row, 1);
    assert_eq!(input_edit.start_position.column, 12);
}

#[test]
fn syntax_edit_multiline_replacement_updates_points() {
    let source = "abc\ndef\n";
    let edit = SyntaxEdit::from_text_change(source, 1, 5, "X\nYZ");
    assert_eq!(edit.start_position, (0, 1));
    assert_eq!(edit.old_end_position, (1, 1));
    assert_eq!(edit.new_end_position, (1, 2));
    assert_eq!(edit.new_end_byte, 1 + 4);
}

#[test]
fn parse_is_skipped_when_source_is_unchanged() {
    let source = "fn main() {\n    let x = 1;\n}\n";
    let mut document = DocumentSyntax::new(LanguageId::Rust);
    document.parse(source);
    let first_count = document.parse_count();
    let first_highlights = document.highlights().to_vec();
    assert_eq!(first_count, 1);

    document.parse(source);
    assert_eq!(document.parse_count(), first_count);
    assert_eq!(document.highlights(), first_highlights.as_slice());

    document.parse("fn main() {\n    let x = 2;\n}\n");
    assert_eq!(document.parse_count(), first_count + 1);
}

#[test]
fn incremental_edit_updates_highlights() {
    let source = "fn main() {\n    let value = 42;\n}\n";
    let mut document = DocumentSyntax::new(LanguageId::Rust);
    document.parse(source);
    assert_eq!(
        highlighted_text(&document, source, HighlightGroup::Number),
        vec!["42"]
    );
    assert!(highlighted_text(&document, source, HighlightGroup::String).is_empty());

    let old_start = source.find("42").unwrap();
    let (new_source, edit) = replace_range(source, old_start, old_start + 2, "\"hello\"");
    document.apply_edit(edit, &new_source);
    assert_eq!(document.parse_count(), 2);
    assert_valid_spans(&new_source, &document);
    assert!(
        highlighted_text(&document, &new_source, HighlightGroup::Number).is_empty(),
        "old number should no longer be highlighted: {:?}",
        document.highlights()
    );
    assert_eq!(
        highlighted_text(&document, &new_source, HighlightGroup::String),
        vec!["\"hello\""]
    );
    assert!(!document.has_parse_error());

    let insert_at = new_source.find('}').unwrap();
    let (final_source, second_edit) = replace_range(
        &new_source,
        insert_at,
        insert_at,
        "    // added\n    let count = 7;\n",
    );
    document.apply_edit(second_edit, &final_source);
    assert_eq!(document.parse_count(), 3);
    assert_valid_spans(&final_source, &document);
    assert_eq!(
        highlighted_text(&document, &final_source, HighlightGroup::Number),
        vec!["7"]
    );
    assert!(
        highlighted_text(&document, &final_source, HighlightGroup::Comment)
            .iter()
            .any(|text| text.contains("added"))
    );
    assert_eq!(
        highlighted_text(&document, &final_source, HighlightGroup::String),
        vec!["\"hello\""]
    );
}

#[test]
fn incremental_edit_across_languages() {
    let python = "def main():\n    value = 1\n    return value\n";
    let mut document = DocumentSyntax::new(LanguageId::Python);
    document.parse(python);
    assert_eq!(
        highlighted_text(&document, python, HighlightGroup::Number),
        vec!["1"]
    );

    let start = python.find('1').unwrap();
    let (new_python, edit) = replace_range(python, start, start + 1, "123");
    document.apply_edit(edit, &new_python);
    assert_valid_spans(&new_python, &document);
    assert_eq!(
        highlighted_text(&document, &new_python, HighlightGroup::Number),
        vec!["123"]
    );
}

#[test]
fn set_language_resets_and_reparses() {
    let rust_source = "fn main() {\n    let x = 1;\n}\n";
    let python_source = "def main():\n    x = 1\n";
    let mut document = DocumentSyntax::new(LanguageId::Rust);
    document.parse(rust_source);
    assert!(document
        .highlights()
        .iter()
        .any(|s| s.group == HighlightGroup::Function));

    document.set_language(LanguageId::Python);
    assert_eq!(document.language(), LanguageId::Python);
    assert!(document.highlights().is_empty());
    assert!(document.root_node().is_none());
    assert_eq!(document.parse_count(), 1);

    document.parse(python_source);
    assert!(document
        .highlights()
        .iter()
        .any(|s| s.group == HighlightGroup::Function));
    assert!(document
        .highlights()
        .iter()
        .any(|s| s.group == HighlightGroup::Keyword));
    assert!(document.root_node().is_some());
}

#[test]
fn unicode_source_spans_stay_on_utf8_boundaries() {
    let source =
        "// 日本語コメント\nfn main() {\n    let café = \"héllo 🚀\";\n    let 数 = 42;\n}\n";
    let mut document = DocumentSyntax::new(LanguageId::Rust);
    document.parse(source);
    assert_valid_spans(source, &document);
    let comment = document
        .highlights()
        .iter()
        .find(|span| span.group == HighlightGroup::Comment)
        .expect("comment highlight");
    assert_eq!(comment.text(source), Some("// 日本語コメント"));
    let string = document
        .highlights()
        .iter()
        .find(|span| span.group == HighlightGroup::String)
        .expect("string highlight");
    assert_eq!(string.text(source), Some("\"héllo 🚀\""));

    let start = source.find('4').unwrap();
    let (new_source, edit) = replace_range(source, start, start + 2, "99");
    document.apply_edit(edit, &new_source);
    assert_valid_spans(&new_source, &document);
    assert!(highlighted_text(&document, &new_source, HighlightGroup::Number).contains(&"99"));
}

#[test]
fn empty_and_whitespace_documents_are_safe() {
    for language in [
        LanguageId::Rust,
        LanguageId::JavaScript,
        LanguageId::TypeScript,
        LanguageId::Tsx,
        LanguageId::Python,
        LanguageId::C,
        LanguageId::Cpp,
        LanguageId::Go,
        LanguageId::Json,
        LanguageId::Toml,
        LanguageId::Markdown,
        LanguageId::Bash,
        LanguageId::Html,
        LanguageId::Css,
        LanguageId::Yaml,
        LanguageId::Plain,
    ] {
        for source in ["", "   \n\t\n"] {
            let mut document = DocumentSyntax::new(language);
            document.parse(source);
            assert!(
                document.highlights().is_empty(),
                "{language:?} empty highlights"
            );
            assert!(document.folds().is_empty(), "{language:?} empty folds");
            assert!(
                !document.has_parse_error(),
                "{language:?} empty parse error"
            );
            assert!(document.line_byte_range(0).is_some());
            assert!(document.line_byte_range(document.line_count()).is_none());
        }
    }
}

#[test]
fn malformed_syntax_is_tolerated_without_panics() {
    let cases: &[(LanguageId, &str)] = &[
        (LanguageId::Rust, "fn main( { let x = ; /* unclosed"),
        (LanguageId::JavaScript, "function broken( { return ;"),
        (LanguageId::Python, "def broken(:\n    pass"),
        (LanguageId::C, "int main( { return"),
        (LanguageId::Cpp, "class { public: int x = ;"),
        (LanguageId::Go, "func broken( {"),
        (LanguageId::Json, "{\"a\": [1, 2"),
        (LanguageId::Toml, "title = \"unclosed\n[["),
        (LanguageId::Markdown, "```\nunclosed fence"),
        (LanguageId::Bash, "if then fi (((( "),
        (LanguageId::Html, "<div><span></div>"),
        (LanguageId::Css, "body { color: "),
        (LanguageId::Yaml, "a: [1, 2\n\t- broken: : :"),
        (LanguageId::TypeScript, "interface X { a: "),
        (LanguageId::Tsx, "<div><X"),
    ];
    for (language, source) in cases {
        let mut document = DocumentSyntax::new(*language);
        document.parse(source);
        assert_valid_spans(source, &document);
        for fold in document.folds() {
            assert!(fold.start_line < fold.end_line);
        }
        let _ = document.has_parse_error();
        let _ = document.highlights();
        let _ = document.folds();
        let _ = document.root_node().is_some();
    }

    for (language, source) in [
        (LanguageId::Rust, "fn main( { let x = ; /* unclosed"),
        (LanguageId::JavaScript, "function broken( { return ;"),
        (LanguageId::Json, "{\"a\": [1, 2"),
    ] {
        let mut document = DocumentSyntax::new(language);
        document.parse(source);
        assert!(
            document.has_parse_error(),
            "expected parse error for {language:?}"
        );
    }
}

#[test]
fn line_helpers_expose_cached_highlights() {
    let source = "// line zero\nfn main() {\n    let x = 42;\n}\n";
    let mut document = DocumentSyntax::new(LanguageId::Rust);
    document.parse(source);
    assert_eq!(document.line_count(), 5);

    let line0 = document.highlights_for_line(0);
    assert!(line0
        .iter()
        .any(|span| span.group == HighlightGroup::Comment));
    assert!(line0
        .iter()
        .all(|span| span.start_byte < source.find('\n').unwrap()));

    let line2 = document.highlights_for_line(2);
    assert!(line2
        .iter()
        .any(|span| span.group == HighlightGroup::Number));
    assert!(line2.iter().all(|span| span.text(source).is_some()));

    assert!(document.highlights_for_line(10_000).is_empty());
    assert!(document.highlights_for_line(4).is_empty());
    assert!(document.highlights_in_byte_range(0, 0).is_empty());
    assert!(!document
        .highlights_in_byte_range(0, source.len())
        .is_empty());
}

#[test]
fn multiline_comment_highlight_intersects_lines() {
    let source = "/* line one\nline two\nline three */\nfn main() {}\n";
    let mut document = DocumentSyntax::new(LanguageId::Rust);
    document.parse(source);
    assert!(document
        .highlights_for_line(0)
        .iter()
        .any(|span| span.group == HighlightGroup::Comment));
    assert!(document
        .highlights_for_line(1)
        .iter()
        .any(|span| span.group == HighlightGroup::Comment));
    assert!(document
        .highlights_for_line(2)
        .iter()
        .any(|span| span.group == HighlightGroup::Comment));
    assert!(document
        .highlights_for_line(3)
        .iter()
        .any(|span| span.group == HighlightGroup::Keyword));
}

#[test]
fn registry_exposes_languages_and_queries() {
    use lugide_syntax::LanguageRegistry;
    let registry = LanguageRegistry::new();
    for language in [
        LanguageId::Rust,
        LanguageId::JavaScript,
        LanguageId::TypeScript,
        LanguageId::Tsx,
        LanguageId::Python,
        LanguageId::C,
        LanguageId::Cpp,
        LanguageId::Go,
        LanguageId::Json,
        LanguageId::Toml,
        LanguageId::Markdown,
        LanguageId::Bash,
        LanguageId::Html,
        LanguageId::Css,
        LanguageId::Yaml,
    ] {
        assert!(registry.language(language).is_some(), "{language:?}");
        assert!(language.language().is_some());
        assert!(registry.highlight_query(language).is_some(), "{language:?}");
    }
    assert!(registry.language(LanguageId::Plain).is_none());
    assert!(registry.language_for_name("rust").is_some());
    assert!(registry.language_for_name("nope").is_none());
}
