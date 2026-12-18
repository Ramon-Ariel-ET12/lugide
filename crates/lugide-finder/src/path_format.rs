//! Single authoritative display-path formatting for every Finder source.
//!
//! Paths are normalized lexically (without resolving symlinks or touching the
//! filesystem) and rendered with `/` separators. Display priority:
//! 1. workspace-relative when inside the active workspace root;
//! 2. `~/…` when outside the workspace but inside the user's home directory;
//! 3. absolute path otherwise.

use std::path::{Component, Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PathFormatContext {
    pub workspace_root: Option<PathBuf>,
    pub home: Option<PathBuf>,
}

impl PathFormatContext {
    pub fn new(workspace_root: Option<PathBuf>, home: Option<PathBuf>) -> Self {
        Self {
            workspace_root,
            home,
        }
    }

    pub fn for_workspace(workspace_root: impl Into<PathBuf>) -> Self {
        Self {
            workspace_root: Some(workspace_root.into()),
            home: home_dir_from_env(),
        }
    }

    pub fn with_home(mut self, home: Option<PathBuf>) -> Self {
        self.home = home;
        self
    }

    pub fn format(&self, path: &Path) -> String {
        format_path(path, self.workspace_root.as_deref(), self.home.as_deref())
    }
}

pub fn home_dir_from_env() -> Option<PathBuf> {
    std::env::var_os("HOME")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .filter(|value| !value.is_empty())
        .map(PathBuf::from)
}

pub fn format_path(path: &Path, workspace_root: Option<&Path>, home: Option<&Path>) -> String {
    let normalized = lexical_normalize(path);
    if let Some(root) = workspace_root.map(lexical_normalize) {
        if has_meaningful_prefix(&root) {
            if let Ok(relative) = normalized.strip_prefix(&root) {
                let text = slashes(relative);
                return if text.is_empty() {
                    ".".to_string()
                } else {
                    text
                };
            }
        }
    }
    if let Some(home) = home.map(lexical_normalize) {
        if has_meaningful_prefix(&home) {
            if let Ok(relative) = normalized.strip_prefix(&home) {
                let text = slashes(relative);
                return if text.is_empty() {
                    "~".to_string()
                } else {
                    format!("~/{text}")
                };
            }
        }
    }
    slashes(&normalized)
}

fn has_meaningful_prefix(path: &Path) -> bool {
    path.components()
        .any(|component| matches!(component, Component::Normal(_)))
}

fn lexical_normalize(path: &Path) -> PathBuf {
    let mut components: Vec<Component<'_>> = Vec::new();
    for component in path.components() {
        match component {
            Component::CurDir => {}
            Component::ParentDir => match components.last() {
                Some(Component::Normal(_)) => {
                    components.pop();
                }
                Some(Component::RootDir) | Some(Component::Prefix(_)) => {}
                _ => components.push(component),
            },
            other => components.push(other),
        }
    }
    if components.is_empty() {
        PathBuf::from(".")
    } else {
        components.iter().collect()
    }
}

fn slashes(path: &Path) -> String {
    path.to_string_lossy().replace('\\', "/")
}
