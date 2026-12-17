use lugide_syntax::{DocumentSyntax, FoldRange, LanguageId};

fn folds(language: LanguageId, source: &str) -> Vec<FoldRange> {
    let mut document = DocumentSyntax::new(language);
    document.parse(source);
    document.folds().to_vec()
}

fn assert_valid_folds(folds: &[FoldRange]) {
    for window in folds.windows(2) {
        assert!(
            window[0].start_line <= window[1].start_line,
            "folds are not sorted: {folds:?}"
        );
    }
    for fold in folds {
        assert!(
            fold.start_line < fold.end_line,
            "single-line fold emitted: {fold:?}"
        );
    }
    let mut deduped = folds.to_vec();
    deduped.dedup();
    assert_eq!(deduped.len(), folds.len(), "duplicate folds: {folds:?}");
}

#[test]
fn rust_nested_folds_are_multiline_sorted_and_nested() {
    let source = "fn outer() {\n    if true {\n        let x = 1;\n    }\n    let y = 2;\n}\n";
    let ranges = folds(LanguageId::Rust, source);
    assert!(!ranges.is_empty());
    assert_valid_folds(&ranges);
    assert!(
        ranges
            .iter()
            .any(|fold| fold.start_line == 0 && fold.end_line == 5),
        "missing outer fold: {ranges:?}"
    );
    assert!(
        ranges
            .iter()
            .any(|fold| fold.start_line <= 1 && fold.end_line >= 3 && fold.end_line < 5),
        "missing nested fold: {ranges:?}"
    );
}

#[test]
fn python_folds_function_and_block() {
    let source = "def outer():\n    if True:\n        x = 1\n    y = 2\n\nprint(y)\n";
    let ranges = folds(LanguageId::Python, source);
    assert!(!ranges.is_empty());
    assert_valid_folds(&ranges);
    assert!(
        ranges
            .iter()
            .any(|fold| fold.start_line == 0 && fold.end_line >= 3),
        "missing python function fold: {ranges:?}"
    );
    assert!(
        ranges.iter().any(|fold| fold.start_line >= 1
            && fold.end_line <= 4
            && fold.end_line > fold.start_line),
        "missing python nested fold: {ranges:?}"
    );
}

#[test]
fn javascript_and_c_folds() {
    let js = "function run() {\n  if (true) {\n    return 1;\n  }\n  return 2;\n}\n";
    let js_folds = folds(LanguageId::JavaScript, js);
    assert_valid_folds(&js_folds);
    assert!(js_folds
        .iter()
        .any(|fold| fold.start_line == 0 && fold.end_line == 5));

    let c = "int main(void) {\n    if (1) {\n        return 0;\n    }\n    return 1;\n}\n";
    let c_folds = folds(LanguageId::C, c);
    assert_valid_folds(&c_folds);
    assert!(c_folds
        .iter()
        .any(|fold| fold.start_line == 0 && fold.end_line == 5));
    assert!(c_folds
        .iter()
        .any(|fold| fold.start_line == 1 && fold.end_line == 3));
}

#[test]
fn json_object_and_array_folds() {
    let source = "{\n  \"items\": [\n    1,\n    2\n  ]\n}\n";
    let ranges = folds(LanguageId::Json, source);
    assert_valid_folds(&ranges);
    assert!(ranges
        .iter()
        .any(|fold| fold.start_line == 0 && fold.end_line == 5));
    assert!(ranges
        .iter()
        .any(|fold| fold.start_line == 1 && fold.end_line == 4));
}

#[test]
fn yaml_multiline_mapping_folds() {
    let source = "root:\n  child:\n    - one\n    - two\nother: 1\n";
    let ranges = folds(LanguageId::Yaml, source);
    assert!(!ranges.is_empty());
    assert_valid_folds(&ranges);
    assert!(ranges
        .iter()
        .any(|fold| fold.start_line == 0 && fold.end_line >= 3));
}

#[test]
fn markdown_sections_and_fenced_code_folds() {
    let source = "# Title\n\n```rust\nfn main() {\n}\n```\n\ntext\n";
    let ranges = folds(LanguageId::Markdown, source);
    assert!(!ranges.is_empty());
    assert_valid_folds(&ranges);
    assert!(
        ranges
            .iter()
            .any(|fold| fold.start_line <= 2 && fold.end_line >= 5),
        "missing markdown fenced block/section fold: {ranges:?}"
    );
}

#[test]
fn html_element_folds() {
    let source = "<div>\n  <section>\n    <p>hi</p>\n  </section>\n</div>\n";
    let ranges = folds(LanguageId::Html, source);
    assert_valid_folds(&ranges);
    assert!(ranges
        .iter()
        .any(|fold| fold.start_line == 0 && fold.end_line >= 4));
}

#[test]
fn multiline_comments_and_blocks_fold() {
    let rust = "/* line one\nline two */\nfn main() {}\n";
    let rust_folds = folds(LanguageId::Rust, rust);
    assert_valid_folds(&rust_folds);
    assert!(rust_folds
        .iter()
        .any(|fold| fold.start_line == 0 && fold.end_line == 1));

    let c = "int main() {\n    const char *s = \"line one\\n\"\n        \"line two\";\n    return 0;\n}\n";
    let c_folds = folds(LanguageId::C, c);
    assert_valid_folds(&c_folds);
    assert!(c_folds
        .iter()
        .any(|fold| fold.start_line == 0 && fold.end_line == 4));
}

#[test]
fn single_line_documents_have_no_folds() {
    assert!(folds(LanguageId::Rust, "fn main() {}\n").is_empty());
    assert!(folds(LanguageId::JavaScript, "function f() { return 1; }\n").is_empty());
    assert!(folds(LanguageId::Json, "{\"a\": [1, 2]}\n").is_empty());
    assert!(folds(LanguageId::Plain, "line one\nline two\n").is_empty());
}
