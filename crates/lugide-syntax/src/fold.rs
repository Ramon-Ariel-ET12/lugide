use std::collections::BTreeSet;

use tree_sitter::Node;

/// A 0-based inclusive line range that can be folded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FoldRange {
    pub start_line: usize,
    pub end_line: usize,
}

pub(crate) fn collect_folds(root: Node<'_>) -> Vec<FoldRange> {
    let root_id = root.id();
    let mut unique: BTreeSet<(usize, usize)> = BTreeSet::new();
    let mut stack = vec![root];

    while let Some(node) = stack.pop() {
        let start_line = node.start_position().row;
        let end_line = node.end_position().row;
        if node.id() != root_id && start_line < end_line && is_foldable(node) {
            unique.insert((start_line, end_line));
        }

        let mut cursor = node.walk();
        let children: Vec<Node<'_>> = node.children(&mut cursor).collect();
        for child in children.into_iter().rev() {
            stack.push(child);
        }
    }

    let mut folds: Vec<FoldRange> = unique
        .into_iter()
        .map(|(start_line, end_line)| FoldRange {
            start_line,
            end_line,
        })
        .collect();
    folds.sort_by(|a, b| {
        a.start_line
            .cmp(&b.start_line)
            .then_with(|| b.end_line.cmp(&a.end_line))
    });
    folds
}

fn is_foldable(node: Node<'_>) -> bool {
    let kind = node.kind();
    if kind.contains("comment") {
        return true;
    }
    if is_multiline_string_or_heredoc(kind) {
        return true;
    }
    if has_brace_like_delimiters(node) {
        return true;
    }
    is_container_kind(kind)
}

fn is_multiline_string_or_heredoc(kind: &str) -> bool {
    if kind.contains("escape") || kind.contains("marker") || kind.contains("delimiter") {
        return false;
    }
    (kind.contains("string") && !kind.contains("interpolation"))
        || kind.contains("heredoc")
        || kind.contains("template")
        || kind.contains("block_scalar")
}

fn has_brace_like_delimiters(node: Node<'_>) -> bool {
    let mut children: Vec<Node<'_>> = Vec::new();
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if !child.is_extra() {
            children.push(child);
        }
    }
    if children.len() < 2 {
        return false;
    }
    let first = children.first().map(|c| c.kind()).unwrap_or("");
    let last = children.last().map(|c| c.kind()).unwrap_or("");
    matches!((first, last), ("{", "}") | ("[", "]") | ("(", ")"))
}

fn is_container_kind(kind: &str) -> bool {
    matches!(
        kind,
        "block"
            | "compound_statement"
            | "statement_block"
            | "class_body"
            | "declaration_list"
            | "field_declaration_list"
            | "enum_body"
            | "switch_body"
            | "interface_body"
            | "field_initializer_list"
            | "function_definition"
            | "function_declaration"
            | "function_item"
            | "function_signature_item"
            | "method_definition"
            | "method_declaration"
            | "class_definition"
            | "class_declaration"
            | "struct_item"
            | "struct_specifier"
            | "enum_item"
            | "enum_declaration"
            | "impl_item"
            | "trait_item"
            | "interface_declaration"
            | "type_declaration"
            | "namespace_definition"
            | "if_statement"
            | "if_expression"
            | "for_statement"
            | "for_in_statement"
            | "for_expression"
            | "while_statement"
            | "while_expression"
            | "loop_expression"
            | "switch_statement"
            | "try_statement"
            | "with_statement"
            | "match_statement"
            | "match_expression"
            | "case_statement"
            | "case_clause"
            | "repeat_statement"
            | "do_statement"
            | "decorated_definition"
            | "block_mapping"
            | "block_sequence"
            | "block_mapping_pair"
            | "flow_mapping"
            | "flow_sequence"
            | "mapping"
            | "sequence"
            | "fenced_code_block"
            | "indented_code_block"
            | "block_quote"
            | "section"
            | "table"
            | "array_table"
            | "array"
            | "inline_table"
            | "element"
            | "script_element"
            | "style_element"
            | "module"
    )
}
