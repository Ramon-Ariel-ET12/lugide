use std::path::Path;

use lugide_syntax::LanguageId;

#[test]
fn detects_all_supported_extensions() {
    let cases: &[(&str, LanguageId)] = &[
        ("src/main.rs", LanguageId::Rust),
        ("app.js", LanguageId::JavaScript),
        ("app.mjs", LanguageId::JavaScript),
        ("app.jsx", LanguageId::JavaScript),
        ("app.ts", LanguageId::TypeScript),
        ("app.tsx", LanguageId::Tsx),
        ("script.py", LanguageId::Python),
        ("main.c", LanguageId::C),
        ("main.h", LanguageId::C),
        ("main.cpp", LanguageId::Cpp),
        ("main.hpp", LanguageId::Cpp),
        ("main.go", LanguageId::Go),
        ("data.json", LanguageId::Json),
        ("config.toml", LanguageId::Toml),
        ("README.md", LanguageId::Markdown),
        ("notes.markdown", LanguageId::Markdown),
        ("run.sh", LanguageId::Bash),
        ("index.html", LanguageId::Html),
        ("style.css", LanguageId::Css),
        ("config.yaml", LanguageId::Yaml),
        ("config.yml", LanguageId::Yaml),
        ("notes.txt", LanguageId::Plain),
        ("UPPER.RS", LanguageId::Rust),
    ];
    for (path, expected) in cases {
        assert_eq!(
            LanguageId::detect(Some(Path::new(path)), ""),
            *expected,
            "extension detection for {path}"
        );
    }
}

#[test]
fn detects_special_filenames() {
    assert_eq!(
        LanguageId::detect(Some(Path::new("Cargo.toml")), ""),
        LanguageId::Toml
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("Cargo.lock")), ""),
        LanguageId::Toml
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("pyproject.toml")), ""),
        LanguageId::Toml
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("package.json")), ""),
        LanguageId::Json
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new(".bashrc")), ""),
        LanguageId::Bash
    );
    assert_eq!(
        LanguageId::detect(Some(Path::new("PKGBUILD")), ""),
        LanguageId::Bash
    );
}

#[test]
fn detects_shebangs() {
    let cases: &[(&str, LanguageId)] = &[
        ("#!/bin/bash\necho hi\n", LanguageId::Bash),
        ("#!/bin/sh\necho hi\n", LanguageId::Bash),
        ("#!/usr/bin/env bash\necho hi\n", LanguageId::Bash),
        ("#!/usr/bin/env python3\nprint(1)\n", LanguageId::Python),
        ("#!/usr/bin/python\nprint(1)\n", LanguageId::Python),
        (
            "#!/usr/bin/env -S python3 -u\nprint(1)\n",
            LanguageId::Python,
        ),
        (
            "#!/usr/bin/env node\nconsole.log(1)\n",
            LanguageId::JavaScript,
        ),
        (
            "#!/usr/bin/env ts-node\nlet x: number = 1;\n",
            LanguageId::TypeScript,
        ),
        ("#!/usr/bin/env tsx\nlet x: number = 1;\n", LanguageId::Tsx),
        ("#!/usr/bin/env ruby\nputs 1\n", LanguageId::Plain),
    ];
    for (content, expected) in cases {
        assert_eq!(
            LanguageId::detect(None, content),
            *expected,
            "shebang detection for {content:?}"
        );
    }
    assert_eq!(
        LanguageId::detect(Some(Path::new("script.unknown")), "#!/bin/bash\necho hi\n"),
        LanguageId::Bash
    );
}

#[test]
fn detects_conservative_content_fallback() {
    assert_eq!(
        LanguageId::detect(None, "{\n  \"name\": \"lugide\",\n  \"count\": 42\n}\n"),
        LanguageId::Json
    );
    assert_eq!(
        LanguageId::detect(None, "<!DOCTYPE html>\n<html><body>hi</body></html>\n"),
        LanguageId::Html
    );
    assert_eq!(
        LanguageId::detect(None, "fn main() {\n    println!(\"hi\");\n}\n"),
        LanguageId::Rust
    );
    assert_eq!(
        LanguageId::detect(None, "def main():\n    print(\"hi\")\n"),
        LanguageId::Python
    );
    assert_eq!(
        LanguageId::detect(None, "just some prose"),
        LanguageId::Plain
    );
    assert_eq!(LanguageId::detect(None, ""), LanguageId::Plain);
    assert_eq!(LanguageId::detect(None, "   \n\t\n"), LanguageId::Plain);
    assert_eq!(
        LanguageId::detect(None, "abc\0def {\"a\": 1}"),
        LanguageId::Plain
    );
}

#[test]
fn names_round_trip_and_aliases() {
    let all = [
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
    ];
    for language in all {
        assert_eq!(LanguageId::from_name(language.name()), Some(language));
        assert!(!language.display_name().is_empty());
    }
    assert_eq!(LanguageId::from_name(" C++ "), Some(LanguageId::Cpp));
    assert_eq!(LanguageId::from_name("JS"), Some(LanguageId::JavaScript));
    assert_eq!(LanguageId::from_name("shell"), Some(LanguageId::Bash));
    assert_eq!(LanguageId::from_name("yml"), Some(LanguageId::Yaml));
    assert_eq!(LanguageId::from_name("unknown-language"), None);
}
