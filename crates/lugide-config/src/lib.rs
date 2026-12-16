//! Configuration loading (TOML) and editor option definitions.

use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use thiserror::Error;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OptionValue {
    Bool(bool),
    Int(usize),
}

impl OptionValue {
    pub fn as_bool(&self) -> Option<bool> {
        match self {
            OptionValue::Bool(v) => Some(*v),
            OptionValue::Int(_) => None,
        }
    }

    pub fn as_int(&self) -> Option<usize> {
        match self {
            OptionValue::Int(v) => Some(*v),
            OptionValue::Bool(_) => None,
        }
    }

    pub fn display(&self) -> String {
        match self {
            OptionValue::Bool(v) => {
                if *v {
                    "true".to_string()
                } else {
                    "false".to_string()
                }
            }
            OptionValue::Int(v) => v.to_string(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Options {
    pub number: bool,
    pub relativenumber: bool,
    pub ignorecase: bool,
    pub smartcase: bool,
    pub hlsearch: bool,
    pub wrapscan: bool,
    pub wrap: bool,
    pub tabstop: usize,
    pub shiftwidth: usize,
    pub expandtab: bool,
    pub autoindent: bool,
    pub scrolloff: usize,
    pub showmode: bool,
    pub ruler: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            number: false,
            relativenumber: false,
            ignorecase: false,
            smartcase: false,
            hlsearch: false,
            wrapscan: true,
            wrap: true,
            tabstop: 8,
            shiftwidth: 8,
            expandtab: false,
            autoindent: false,
            scrolloff: 0,
            showmode: true,
            ruler: true,
        }
    }
}

/// Resolve an option name or Vim-style abbreviation to its canonical name.
pub fn canonical_option_name(name: &str) -> Option<&'static str> {
    match name {
        "number" | "nu" => Some("number"),
        "relativenumber" | "rnu" => Some("relativenumber"),
        "ignorecase" | "ic" => Some("ignorecase"),
        "smartcase" | "scs" => Some("smartcase"),
        "hlsearch" | "hls" => Some("hlsearch"),
        "wrapscan" | "ws" => Some("wrapscan"),
        "wrap" => Some("wrap"),
        "tabstop" | "ts" => Some("tabstop"),
        "shiftwidth" | "sw" => Some("shiftwidth"),
        "expandtab" | "et" => Some("expandtab"),
        "autoindent" | "ai" => Some("autoindent"),
        "scrolloff" | "so" => Some("scrolloff"),
        "showmode" | "smd" => Some("showmode"),
        "ruler" | "ru" => Some("ruler"),
        _ => None,
    }
}

/// True if the canonical option is boolean, false if numeric, None if unknown.
pub fn is_boolean_option(name: &str) -> Option<bool> {
    let canonical = canonical_option_name(name)?;
    Some(matches!(
        canonical,
        "number"
            | "relativenumber"
            | "ignorecase"
            | "smartcase"
            | "hlsearch"
            | "wrapscan"
            | "wrap"
            | "expandtab"
            | "autoindent"
            | "showmode"
            | "ruler"
    ))
}

impl Options {
    pub fn names() -> &'static [&'static str] {
        &[
            "number",
            "relativenumber",
            "ignorecase",
            "smartcase",
            "hlsearch",
            "wrapscan",
            "wrap",
            "tabstop",
            "shiftwidth",
            "expandtab",
            "autoindent",
            "scrolloff",
            "showmode",
            "ruler",
        ]
    }

    pub fn get(&self, name: &str) -> Option<OptionValue> {
        let canonical = canonical_option_name(name)?;
        Some(match canonical {
            "number" => OptionValue::Bool(self.number),
            "relativenumber" => OptionValue::Bool(self.relativenumber),
            "ignorecase" => OptionValue::Bool(self.ignorecase),
            "smartcase" => OptionValue::Bool(self.smartcase),
            "hlsearch" => OptionValue::Bool(self.hlsearch),
            "wrapscan" => OptionValue::Bool(self.wrapscan),
            "wrap" => OptionValue::Bool(self.wrap),
            "tabstop" => OptionValue::Int(self.tabstop),
            "shiftwidth" => OptionValue::Int(self.shiftwidth),
            "expandtab" => OptionValue::Bool(self.expandtab),
            "autoindent" => OptionValue::Bool(self.autoindent),
            "scrolloff" => OptionValue::Int(self.scrolloff),
            "showmode" => OptionValue::Bool(self.showmode),
            "ruler" => OptionValue::Bool(self.ruler),
            _ => return None,
        })
    }

    pub fn set(&mut self, name: &str, value: OptionValue) -> Result<(), ConfigError> {
        let canonical = canonical_option_name(name)
            .ok_or_else(|| ConfigError::UnknownOption(name.to_string()))?;
        match (canonical, value) {
            ("number", OptionValue::Bool(v)) => self.number = v,
            ("relativenumber", OptionValue::Bool(v)) => self.relativenumber = v,
            ("ignorecase", OptionValue::Bool(v)) => self.ignorecase = v,
            ("smartcase", OptionValue::Bool(v)) => self.smartcase = v,
            ("hlsearch", OptionValue::Bool(v)) => self.hlsearch = v,
            ("wrapscan", OptionValue::Bool(v)) => self.wrapscan = v,
            ("wrap", OptionValue::Bool(v)) => self.wrap = v,
            ("tabstop", OptionValue::Int(v)) => self.tabstop = v.max(1),
            ("shiftwidth", OptionValue::Int(v)) => self.shiftwidth = v,
            ("expandtab", OptionValue::Bool(v)) => self.expandtab = v,
            ("autoindent", OptionValue::Bool(v)) => self.autoindent = v,
            ("scrolloff", OptionValue::Int(v)) => self.scrolloff = v,
            ("showmode", OptionValue::Bool(v)) => self.showmode = v,
            ("ruler", OptionValue::Bool(v)) => self.ruler = v,
            _ => {
                return Err(ConfigError::InvalidOptionValue {
                    name: canonical.to_string(),
                    value: value.display(),
                })
            }
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MappingConfig {
    pub mode: String,
    pub lhs: String,
    pub rhs: String,
    #[serde(default = "default_true")]
    pub recursive: bool,
    /// Optional convenience field: `noremap = true` is equivalent to `recursive = false`.
    #[serde(default)]
    pub noremap: Option<bool>,
}

fn default_true() -> bool {
    true
}

impl MappingConfig {
    pub fn is_recursive(&self) -> bool {
        if let Some(noremap) = self.noremap {
            if noremap {
                return false;
            }
        }
        self.recursive
    }
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub leader: String,
    pub timeoutlen: u64,
    pub extensions_dir: Option<String>,
    pub mappings: Vec<MappingConfig>,
    pub options: Options,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            leader: "\\".to_string(),
            timeoutlen: 1000,
            extensions_dir: None,
            mappings: Vec::new(),
            options: Options::default(),
        }
    }
}

#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("failed to read configuration {path}: {source}")]
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("failed to parse configuration {path}: {source}")]
    Parse {
        path: PathBuf,
        source: toml::de::Error,
    },
    #[error("E518: Unknown option: {0}")]
    UnknownOption(String),
    #[error("E474: Invalid value '{value}' for option '{name}'")]
    InvalidOptionValue { name: String, value: String },
}

pub fn config_dir() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("lugide");
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".config").join("lugide");
    }
    PathBuf::from(".config").join("lugide")
}

pub fn cache_dir() -> PathBuf {
    if let Some(xdg) = std::env::var_os("XDG_CACHE_HOME") {
        if !xdg.is_empty() {
            return PathBuf::from(xdg).join("lugide");
        }
    }
    if let Some(home) = std::env::var_os("HOME") {
        return PathBuf::from(home).join(".cache").join("lugide");
    }
    PathBuf::from(".cache").join("lugide")
}

pub fn config_path() -> PathBuf {
    config_dir().join("config.toml")
}

/// Expand a leading `~` to the user's home directory.
pub fn expand_tilde(path: &str) -> PathBuf {
    if path == "~" {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home);
        }
    } else if let Some(rest) = path.strip_prefix("~/") {
        if let Some(home) = std::env::var_os("HOME") {
            return PathBuf::from(home).join(rest);
        }
    }
    PathBuf::from(path)
}

impl Config {
    pub fn load() -> Result<Self, ConfigError> {
        let path = config_path();
        if !path.exists() {
            return Ok(Self::default());
        }
        Self::load_from(&path)
    }

    pub fn load_from(path: &Path) -> Result<Self, ConfigError> {
        let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
            path: path.to_path_buf(),
            source,
        })?;
        let config: Config = toml::from_str(&text).map_err(|source| ConfigError::Parse {
            path: path.to_path_buf(),
            source,
        })?;
        Ok(config)
    }

    pub fn timeout_ms(&self) -> u64 {
        if self.timeoutlen == 0 {
            0
        } else {
            self.timeoutlen
        }
    }

    pub fn leader_spec(&self) -> String {
        if self.leader.is_empty() {
            "\\".to_string()
        } else {
            self.leader.clone()
        }
    }

    pub fn extensions_dir(&self) -> PathBuf {
        match &self.extensions_dir {
            Some(dir) => expand_tilde(dir),
            None => config_dir().join("extensions"),
        }
    }
}
