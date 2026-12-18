//! Native Rust configuration loading, validation and snapshot handling.

mod project;

pub use project::{
    commit_config_candidate, compile_config_project, config_project_dir, config_project_exists,
    config_project_manifest, config_sdk_dir, config_snapshot_path, discard_config_candidate,
    ensure_config_sdk, init_config_project, legacy_config_path, migrate_legacy_toml,
    rebuild_config_project, ConfigRebuildResult, MigrationResult,
};

use serde::{Deserialize, Serialize};
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use thiserror::Error;

/// Snapshot API version accepted by this version of Lugide.
pub const CONFIG_API_VERSION: u32 = 1;

const MAX_SNAPSHOT_BYTES: usize = 4 * 1024 * 1024;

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

/// A terminal color specification used by statusline styling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StatuslineColor {
    Reset,
    Black,
    Red,
    Green,
    Yellow,
    Blue,
    Magenta,
    Cyan,
    Gray,
    DarkGray,
    LightRed,
    LightGreen,
    LightYellow,
    LightBlue,
    LightMagenta,
    LightCyan,
    White,
    Rgb(u8, u8, u8),
}

impl StatuslineColor {
    pub fn parse(value: &str) -> Option<Self> {
        let normalized = value.trim().to_ascii_lowercase();
        if let Some(hex) = normalized.strip_prefix('#') {
            if hex.len() == 6 && hex.chars().all(|ch| ch.is_ascii_hexdigit()) {
                let r = u8::from_str_radix(&hex[0..2], 16).ok()?;
                let g = u8::from_str_radix(&hex[2..4], 16).ok()?;
                let b = u8::from_str_radix(&hex[4..6], 16).ok()?;
                return Some(Self::Rgb(r, g, b));
            }
            return None;
        }
        Some(match normalized.as_str() {
            "reset" | "default" => Self::Reset,
            "black" => Self::Black,
            "red" => Self::Red,
            "green" => Self::Green,
            "yellow" => Self::Yellow,
            "blue" => Self::Blue,
            "magenta" => Self::Magenta,
            "cyan" => Self::Cyan,
            "gray" | "grey" => Self::Gray,
            "darkgray" | "dark gray" => Self::DarkGray,
            "lightred" => Self::LightRed,
            "lightgreen" => Self::LightGreen,
            "lightyellow" => Self::LightYellow,
            "lightblue" => Self::LightBlue,
            "lightmagenta" => Self::LightMagenta,
            "lightcyan" => Self::LightCyan,
            "white" => Self::White,
            _ => return None,
        })
    }
}

/// Section of the statusline a component is rendered in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum StatuslineSection {
    #[default]
    Left,
    Center,
    Right,
}

impl StatuslineSection {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Left => "left",
            Self::Center => "center",
            Self::Right => "right",
        }
    }

    pub fn parse(value: &str) -> Option<Self> {
        match value.trim().to_ascii_lowercase().as_str() {
            "left" | "l" => Some(Self::Left),
            "center" | "centre" | "c" => Some(Self::Center),
            "right" | "r" => Some(Self::Right),
            _ => None,
        }
    }
}

/// Display conditions for a statusline component. All set conditions must hold.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StatuslineCondition {
    /// Modes in which the component is shown (empty means any mode).
    pub modes: Vec<String>,
    /// Buffer kinds in which the component is shown: file, unnamed, directory, terminal.
    pub buffer_kinds: Vec<String>,
    pub only_if_modified: bool,
    pub only_if_readonly: bool,
    pub only_if_search_active: bool,
    pub only_if_selection: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StatuslineComponentConfig {
    pub id: String,
    pub enabled: bool,
    pub section: StatuslineSection,
    pub icon: Option<String>,
    pub condition: StatuslineCondition,
    /// Literal text used by custom components (id not in the built-in set).
    pub custom_text: Option<String>,
}

impl Default for StatuslineComponentConfig {
    fn default() -> Self {
        Self {
            id: String::new(),
            enabled: true,
            section: StatuslineSection::Left,
            icon: None,
            condition: StatuslineCondition::default(),
            custom_text: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StatuslineTheme {
    /// Primary accent color name or `#rrggbb`.
    pub accent: String,
    /// Muted/separator color name or `#rrggbb`.
    pub muted: String,
    /// Use colored mode blocks instead of a plain emphasized mode label.
    pub mode_colors: bool,
    /// Dim the statusline of inactive windows.
    pub inactive_dim: bool,
}

impl Default for StatuslineTheme {
    fn default() -> Self {
        Self {
            accent: "cyan".to_string(),
            muted: "darkgray".to_string(),
            mode_colors: true,
            inactive_dim: true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StatuslineConfig {
    pub enabled: bool,
    pub component_separator: String,
    pub section_gap: String,
    pub theme: StatuslineTheme,
    pub components: Vec<StatuslineComponentConfig>,
}

impl Default for StatuslineConfig {
    fn default() -> Self {
        Self {
            enabled: true,
            component_separator: " │ ".to_string(),
            section_gap: "  ".to_string(),
            theme: StatuslineTheme::default(),
            components: default_statusline_components(),
        }
    }
}

pub const STATUSLINE_BUILTIN_COMPONENTS: &[&str] = &[
    "mode",
    "filename",
    "path",
    "modified",
    "readonly",
    "directory",
    "terminal",
    "search",
    "selection",
    "filetype",
    "position",
    "progress",
    "encoding",
    "line_ending",
];

pub const STATUSLINE_BUFFER_KINDS: &[&str] = &["file", "unnamed", "directory", "terminal"];

pub const STATUSLINE_MODES: &[&str] = &[
    "normal",
    "insert",
    "replace",
    "visual",
    "visual_line",
    "visual_block",
    "command_line",
    "terminal",
];

fn statusline_component(id: &str, section: StatuslineSection) -> StatuslineComponentConfig {
    StatuslineComponentConfig {
        id: id.to_string(),
        enabled: true,
        section,
        icon: None,
        condition: StatuslineCondition::default(),
        custom_text: None,
    }
}

pub fn default_statusline_components() -> Vec<StatuslineComponentConfig> {
    use StatuslineSection::{Center, Left, Right};
    let mut components = vec![
        statusline_component("mode", Left),
        statusline_component("filename", Left),
        statusline_component("path", Left),
        statusline_component("modified", Left),
        statusline_component("readonly", Left),
        statusline_component("directory", Left),
        statusline_component("terminal", Left),
        statusline_component("search", Center),
        statusline_component("selection", Center),
        statusline_component("filetype", Right),
        statusline_component("position", Right),
        statusline_component("progress", Right),
        statusline_component("encoding", Right),
        statusline_component("line_ending", Right),
    ];
    for component in &mut components {
        match component.id.as_str() {
            "modified" => component.condition.only_if_modified = true,
            "readonly" => component.condition.only_if_readonly = true,
            "directory" => component.condition.buffer_kinds = vec!["directory".to_string()],
            "terminal" => component.condition.buffer_kinds = vec!["terminal".to_string()],
            "search" => component.condition.only_if_search_active = true,
            "selection" => component.condition.only_if_selection = true,
            _ => {}
        }
    }
    components
}

impl StatuslineCondition {
    pub fn matches(
        &self,
        mode_slug: &str,
        buffer_kind: &str,
        modified: bool,
        readonly: bool,
        search_active: bool,
        selection_active: bool,
    ) -> bool {
        if !self.modes.is_empty() && !self.modes.iter().any(|m| m == mode_slug) {
            return false;
        }
        if !self.buffer_kinds.is_empty() && !self.buffer_kinds.iter().any(|k| k == buffer_kind) {
            return false;
        }
        if self.only_if_modified && !modified {
            return false;
        }
        if self.only_if_readonly && !readonly {
            return false;
        }
        if self.only_if_search_active && !search_active {
            return false;
        }
        if self.only_if_selection && !selection_active {
            return false;
        }
        true
    }
}

impl StatuslineConfig {
    pub fn validate(&self) -> Result<(), String> {
        if self.component_separator.chars().count() > 16 {
            return Err("statusline component_separator is too long (max 16 characters)".into());
        }
        if self.section_gap.chars().count() > 32 {
            return Err("statusline section_gap is too long (max 32 characters)".into());
        }
        if StatuslineColor::parse(&self.theme.accent).is_none() {
            return Err(format!(
                "statusline theme accent has invalid color '{}'",
                self.theme.accent
            ));
        }
        if StatuslineColor::parse(&self.theme.muted).is_none() {
            return Err(format!(
                "statusline theme muted has invalid color '{}'",
                self.theme.muted
            ));
        }
        if self.components.len() > 64 {
            return Err("statusline has too many components (max 64)".into());
        }
        let mut seen = std::collections::HashSet::new();
        for (index, component) in self.components.iter().enumerate() {
            let number = index + 1;
            if component.id.trim().is_empty() {
                return Err(format!(
                    "statusline component #{number}: id must not be empty"
                ));
            }
            if !seen.insert(component.id.as_str()) {
                return Err(format!(
                    "statusline component #{number}: duplicate id '{}'",
                    component.id
                ));
            }
            let builtin = STATUSLINE_BUILTIN_COMPONENTS.contains(&component.id.as_str());
            if !builtin {
                let Some(text) = component.custom_text.as_deref() else {
                    return Err(format!(
                        "statusline component '{}' is not built in and has no custom_text",
                        component.id
                    ));
                };
                if text.chars().count() > 120 {
                    return Err(format!(
                        "statusline custom component '{}' text is too long (max 120 characters)",
                        component.id
                    ));
                }
            }
            if let Some(icon) = &component.icon {
                if icon.chars().count() > 8 {
                    return Err(format!(
                        "statusline component '{}' icon is too long (max 8 characters)",
                        component.id
                    ));
                }
            }
            for mode in &component.condition.modes {
                if !STATUSLINE_MODES.contains(&mode.as_str()) {
                    return Err(format!(
                        "statusline component '{}': invalid mode condition '{mode}'",
                        component.id
                    ));
                }
            }
            for kind in &component.condition.buffer_kinds {
                if !STATUSLINE_BUFFER_KINDS.contains(&kind.as_str()) {
                    return Err(format!(
                        "statusline component '{}': invalid buffer kind condition '{kind}'",
                        component.id
                    ));
                }
            }
        }
        Ok(())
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
    pub syntax: bool,
    pub foldenable: bool,
    pub showmatch: bool,
    pub keyhint: bool,
}

impl Default for Options {
    fn default() -> Self {
        Self {
            number: true,
            relativenumber: true,
            ignorecase: true,
            smartcase: true,
            hlsearch: true,
            wrapscan: true,
            wrap: true,
            tabstop: 4,
            shiftwidth: 4,
            expandtab: true,
            autoindent: true,
            scrolloff: 3,
            showmode: true,
            ruler: true,
            syntax: true,
            foldenable: true,
            showmatch: true,
            keyhint: true,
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
        "syntax" | "syn" => Some("syntax"),
        "foldenable" | "fen" => Some("foldenable"),
        "showmatch" | "sm" => Some("showmatch"),
        "keyhint" => Some("keyhint"),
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
            | "syntax"
            | "foldenable"
            | "showmatch"
            | "keyhint"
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
            "syntax",
            "foldenable",
            "showmatch",
            "keyhint",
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
            "syntax" => OptionValue::Bool(self.syntax),
            "foldenable" => OptionValue::Bool(self.foldenable),
            "showmatch" => OptionValue::Bool(self.showmatch),
            "keyhint" => OptionValue::Bool(self.keyhint),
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
            ("syntax", OptionValue::Bool(v)) => self.syntax = v,
            ("foldenable", OptionValue::Bool(v)) => self.foldenable = v,
            ("showmatch", OptionValue::Bool(v)) => self.showmatch = v,
            ("keyhint", OptionValue::Bool(v)) => self.keyhint = v,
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

/// Sparse option overrides used for buffer-local/window-local defaults and
/// for deserializing snapshots. Unset fields are omitted from serialization.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct OptionsOverrides {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub number: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub relativenumber: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ignorecase: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub smartcase: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hlsearch: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wrapscan: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub wrap: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub tabstop: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub shiftwidth: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub expandtab: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub autoindent: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub scrolloff: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub showmode: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ruler: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub syntax: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub foldenable: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub showmatch: Option<bool>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub keyhint: Option<bool>,
}

impl OptionsOverrides {
    /// True if no overrides are set.
    pub fn is_empty(&self) -> bool {
        self.number.is_none()
            && self.relativenumber.is_none()
            && self.ignorecase.is_none()
            && self.smartcase.is_none()
            && self.hlsearch.is_none()
            && self.wrapscan.is_none()
            && self.wrap.is_none()
            && self.tabstop.is_none()
            && self.shiftwidth.is_none()
            && self.expandtab.is_none()
            && self.autoindent.is_none()
            && self.scrolloff.is_none()
            && self.showmode.is_none()
            && self.ruler.is_none()
            && self.syntax.is_none()
            && self.foldenable.is_none()
            && self.showmatch.is_none()
            && self.keyhint.is_none()
    }

    /// Apply every set override to `options`.
    pub fn apply_to(&self, options: &mut Options) {
        if let Some(value) = self.number {
            options.number = value;
        }
        if let Some(value) = self.relativenumber {
            options.relativenumber = value;
        }
        if let Some(value) = self.ignorecase {
            options.ignorecase = value;
        }
        if let Some(value) = self.smartcase {
            options.smartcase = value;
        }
        if let Some(value) = self.hlsearch {
            options.hlsearch = value;
        }
        if let Some(value) = self.wrapscan {
            options.wrapscan = value;
        }
        if let Some(value) = self.wrap {
            options.wrap = value;
        }
        if let Some(value) = self.tabstop {
            options.tabstop = value;
        }
        if let Some(value) = self.shiftwidth {
            options.shiftwidth = value;
        }
        if let Some(value) = self.expandtab {
            options.expandtab = value;
        }
        if let Some(value) = self.autoindent {
            options.autoindent = value;
        }
        if let Some(value) = self.scrolloff {
            options.scrolloff = value;
        }
        if let Some(value) = self.showmode {
            options.showmode = value;
        }
        if let Some(value) = self.ruler {
            options.ruler = value;
        }
        if let Some(value) = self.syntax {
            options.syntax = value;
        }
        if let Some(value) = self.foldenable {
            options.foldenable = value;
        }
        if let Some(value) = self.showmatch {
            options.showmatch = value;
        }
        if let Some(value) = self.keyhint {
            options.keyhint = value;
        }
    }

    /// Return the set overrides as `(canonical option name, value)` pairs.
    pub fn to_pairs(&self) -> Vec<(String, OptionValue)> {
        let mut pairs = Vec::new();
        if let Some(value) = self.number {
            pairs.push(("number".to_string(), OptionValue::Bool(value)));
        }
        if let Some(value) = self.relativenumber {
            pairs.push(("relativenumber".to_string(), OptionValue::Bool(value)));
        }
        if let Some(value) = self.ignorecase {
            pairs.push(("ignorecase".to_string(), OptionValue::Bool(value)));
        }
        if let Some(value) = self.smartcase {
            pairs.push(("smartcase".to_string(), OptionValue::Bool(value)));
        }
        if let Some(value) = self.hlsearch {
            pairs.push(("hlsearch".to_string(), OptionValue::Bool(value)));
        }
        if let Some(value) = self.wrapscan {
            pairs.push(("wrapscan".to_string(), OptionValue::Bool(value)));
        }
        if let Some(value) = self.wrap {
            pairs.push(("wrap".to_string(), OptionValue::Bool(value)));
        }
        if let Some(value) = self.tabstop {
            pairs.push(("tabstop".to_string(), OptionValue::Int(value)));
        }
        if let Some(value) = self.shiftwidth {
            pairs.push(("shiftwidth".to_string(), OptionValue::Int(value)));
        }
        if let Some(value) = self.expandtab {
            pairs.push(("expandtab".to_string(), OptionValue::Bool(value)));
        }
        if let Some(value) = self.autoindent {
            pairs.push(("autoindent".to_string(), OptionValue::Bool(value)));
        }
        if let Some(value) = self.scrolloff {
            pairs.push(("scrolloff".to_string(), OptionValue::Int(value)));
        }
        if let Some(value) = self.showmode {
            pairs.push(("showmode".to_string(), OptionValue::Bool(value)));
        }
        if let Some(value) = self.ruler {
            pairs.push(("ruler".to_string(), OptionValue::Bool(value)));
        }
        if let Some(value) = self.syntax {
            pairs.push(("syntax".to_string(), OptionValue::Bool(value)));
        }
        if let Some(value) = self.foldenable {
            pairs.push(("foldenable".to_string(), OptionValue::Bool(value)));
        }
        if let Some(value) = self.showmatch {
            pairs.push(("showmatch".to_string(), OptionValue::Bool(value)));
        }
        if let Some(value) = self.keyhint {
            pairs.push(("keyhint".to_string(), OptionValue::Bool(value)));
        }
        pairs
    }
}

fn validate_overrides(label: &str, overrides: &OptionsOverrides) -> Result<(), String> {
    if overrides.tabstop == Some(0) {
        Err(format!("{label}.tabstop must be at least 1 (got 0)"))
    } else {
        Ok(())
    }
}

pub(crate) fn validate_options(options: &Options) -> Result<(), String> {
    if options.tabstop == 0 {
        Err("option 'tabstop' must be at least 1 (got 0)".to_string())
    } else {
        Ok(())
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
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

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    pub leader: String,
    pub timeoutlen: u64,
    pub extensions_dir: Option<String>,
    pub mappings: Vec<MappingConfig>,
    pub options: Options,
    pub buffer_options: OptionsOverrides,
    pub window_options: OptionsOverrides,
    pub statusline: StatuslineConfig,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            leader: "<Space>".to_string(),
            timeoutlen: 1000,
            extensions_dir: None,
            mappings: Vec::new(),
            options: Options::default(),
            buffer_options: OptionsOverrides::default(),
            window_options: OptionsOverrides::default(),
            statusline: StatuslineConfig::default(),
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
    #[error("failed to write configuration {path}: {source}")]
    Write {
        path: PathBuf,
        source: std::io::Error,
    },
    #[error("failed to parse legacy configuration {path}: {source}")]
    Parse {
        path: PathBuf,
        source: toml::de::Error,
    },
    #[error("configuration snapshot error: {0}")]
    Snapshot(String),
    #[error("configuration build error: {0}")]
    Build(String),
    #[error("configuration migration error: {0}")]
    Migration(String),
    #[error("failed to inherit configuration: {0}")]
    Inherit(String),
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

/// Legacy TOML path. Kept only for migration and the "TOML is no longer read"
/// notice; it is never loaded as active configuration.
pub fn config_path() -> PathBuf {
    legacy_config_path()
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
    /// Load the active configuration snapshot, falling back to defaults.
    ///
    /// This never reads TOML. Prefer [`load_startup`] to receive notices.
    pub fn load() -> Result<Self, ConfigError> {
        Ok(load_startup().config)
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ConfigSource {
    Snapshot,
    Defaults,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LoadedConfig {
    pub config: Config,
    pub notices: Vec<String>,
    pub source: ConfigSource,
}

pub(crate) fn canonical_mapping_mode(mode: &str) -> Option<&'static str> {
    match mode.trim().to_ascii_lowercase().as_str() {
        "n" | "normal" => Some("normal"),
        "i" | "insert" => Some("insert"),
        "v" | "visual" | "x" => Some("visual"),
        "c" | "cmdline" | "command" | "command-line" | "command_line" => Some("cmdline"),
        "t" | "terminal" => Some("terminal"),
        _ => None,
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SnapshotOptions {
    number: bool,
    relativenumber: bool,
    ignorecase: bool,
    smartcase: bool,
    hlsearch: bool,
    wrapscan: bool,
    wrap: bool,
    tabstop: usize,
    shiftwidth: usize,
    expandtab: bool,
    autoindent: bool,
    scrolloff: usize,
    showmode: bool,
    ruler: bool,
    #[serde(default = "default_true")]
    syntax: bool,
    #[serde(default = "default_true")]
    foldenable: bool,
    #[serde(default = "default_true")]
    showmatch: bool,
    #[serde(default = "default_true")]
    keyhint: bool,
}

impl From<SnapshotOptions> for Options {
    fn from(value: SnapshotOptions) -> Self {
        Options {
            number: value.number,
            relativenumber: value.relativenumber,
            ignorecase: value.ignorecase,
            smartcase: value.smartcase,
            hlsearch: value.hlsearch,
            wrapscan: value.wrapscan,
            wrap: value.wrap,
            tabstop: value.tabstop,
            shiftwidth: value.shiftwidth,
            expandtab: value.expandtab,
            autoindent: value.autoindent,
            scrolloff: value.scrolloff,
            showmode: value.showmode,
            ruler: value.ruler,
            syntax: value.syntax,
            foldenable: value.foldenable,
            showmatch: value.showmatch,
            keyhint: value.keyhint,
        }
    }
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct SnapshotMapping {
    mode: String,
    lhs: String,
    rhs: String,
    recursive: bool,
}

#[derive(Debug, Deserialize)]
#[serde(deny_unknown_fields)]
struct ConfigSnapshot {
    api_version: u32,
    leader: String,
    timeoutlen: u64,
    extensions_dir: Option<String>,
    options: SnapshotOptions,
    buffer_options: OptionsOverrides,
    window_options: OptionsOverrides,
    mappings: Vec<SnapshotMapping>,
    #[serde(default)]
    statusline: StatuslineConfig,
}

fn snapshot_into_config(snapshot: ConfigSnapshot) -> Result<Config, String> {
    if snapshot.api_version != CONFIG_API_VERSION {
        return Err(format!(
            "unsupported api_version {} (expected {})",
            snapshot.api_version, CONFIG_API_VERSION
        ));
    }
    let options: Options = snapshot.options.into();
    validate_options(&options).map_err(|reason| format!("options: {reason}"))?;
    validate_overrides("buffer_options", &snapshot.buffer_options)?;
    validate_overrides("window_options", &snapshot.window_options)?;
    snapshot
        .statusline
        .validate()
        .map_err(|reason| format!("statusline: {reason}"))?;

    let leader = snapshot.leader;
    if leader.is_empty() {
        return Err("leader must not be empty".to_string());
    }
    let leader_keys = lugide_input::parse_key_notation(&leader, None)
        .map_err(|error| format!("invalid leader '{leader}': {error}"))?;
    let Some(&leader_key) = leader_keys.first() else {
        return Err("leader must expand to at least one key".to_string());
    };

    let mut mappings = Vec::with_capacity(snapshot.mappings.len());
    for (index, mapping) in snapshot.mappings.into_iter().enumerate() {
        let number = index + 1;
        let mode = canonical_mapping_mode(&mapping.mode)
            .ok_or_else(|| format!("mapping #{number}: invalid mode '{}'", mapping.mode))?;
        if mapping.lhs.is_empty() {
            return Err(format!("mapping #{number}: lhs must not be empty"));
        }
        let lhs_keys =
            lugide_input::parse_key_notation(&mapping.lhs, Some(leader_key)).map_err(|error| {
                format!("mapping #{number}: invalid lhs '{}': {error}", mapping.lhs)
            })?;
        if lhs_keys.is_empty() {
            return Err(format!("mapping #{number}: lhs must not be empty"));
        }
        lugide_input::parse_key_notation(&mapping.rhs, Some(leader_key)).map_err(|error| {
            format!("mapping #{number}: invalid rhs '{}': {error}", mapping.rhs)
        })?;
        mappings.push(MappingConfig {
            mode: mode.to_string(),
            lhs: mapping.lhs,
            rhs: mapping.rhs,
            recursive: mapping.recursive,
            noremap: None,
        });
    }

    Ok(Config {
        leader,
        timeoutlen: snapshot.timeoutlen,
        extensions_dir: snapshot.extensions_dir,
        mappings,
        options,
        buffer_options: snapshot.buffer_options,
        window_options: snapshot.window_options,
        statusline: snapshot.statusline,
    })
}

pub(crate) fn parse_snapshot_bytes(bytes: &[u8]) -> Result<Config, String> {
    if bytes.len() > MAX_SNAPSHOT_BYTES {
        return Err(format!(
            "snapshot exceeds the {} byte limit",
            MAX_SNAPSHOT_BYTES
        ));
    }
    let text = std::str::from_utf8(bytes)
        .map_err(|error| format!("snapshot is not valid UTF-8: {error}"))?;
    let snapshot: ConfigSnapshot =
        serde_json::from_str(text).map_err(|error| format!("invalid snapshot JSON: {error}"))?;
    snapshot_into_config(snapshot)
}

fn read_snapshot_file(path: &Path) -> Result<Vec<u8>, String> {
    let file =
        File::open(path).map_err(|error| format!("failed to open {}: {error}", path.display()))?;
    let mut bytes = Vec::new();
    let mut reader = file.take((MAX_SNAPSHOT_BYTES + 1) as u64);
    reader
        .read_to_end(&mut bytes)
        .map_err(|error| format!("failed to read {}: {error}", path.display()))?;
    if bytes.len() > MAX_SNAPSHOT_BYTES {
        return Err(format!(
            "snapshot exceeds the {} byte limit",
            MAX_SNAPSHOT_BYTES
        ));
    }
    Ok(bytes)
}

fn load_snapshot(path: &Path) -> Result<Config, String> {
    let bytes = read_snapshot_file(path)?;
    parse_snapshot_bytes(&bytes)
}

/// Load the last valid configuration snapshot for startup.
///
/// Missing snapshots yield defaults. Invalid snapshots yield defaults plus an
/// error notice. The editor never exits because of a bad configuration, and a
/// bad snapshot is never partially applied.
pub fn load_startup() -> LoadedConfig {
    let snapshot_path = config_snapshot_path();
    let legacy_path = legacy_config_path();
    let mut notices = Vec::new();

    let loaded = if snapshot_path.exists() {
        match load_snapshot(&snapshot_path) {
            Ok(config) => Some(config),
            Err(error) => {
                notices.push(format!(
                    "configuration snapshot {} is invalid ({error}); using defaults",
                    snapshot_path.display()
                ));
                None
            }
        }
    } else {
        None
    };

    if legacy_path.exists() {
        notices.push(format!(
            "legacy TOML configuration {} is no longer read; run :LugideMigrateConfig to migrate it to a Rust configuration project",
            legacy_path.display()
        ));
    }

    match loaded {
        Some(config) => LoadedConfig {
            config,
            notices,
            source: ConfigSource::Snapshot,
        },
        None => LoadedConfig {
            config: Config::default(),
            notices,
            source: ConfigSource::Defaults,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_has_productive_editor_defaults() {
        let config = Config::default();
        assert_eq!(config.leader, "<Space>");
        assert!(config.options.number);
        assert!(config.options.relativenumber);
        assert!(config.options.ignorecase);
        assert!(config.options.smartcase);
        assert!(config.options.hlsearch);
        assert!(config.options.autoindent);
        assert!(config.options.expandtab);
        assert_eq!(config.options.tabstop, 4);
        assert_eq!(config.options.shiftwidth, 4);
        assert_eq!(config.options.scrolloff, 3);
        assert!(config.options.syntax);
        assert!(config.options.foldenable);
        assert!(config.options.showmatch);
        assert!(config.options.keyhint);
    }

    #[test]
    fn option_canonical_names_and_overrides_cover_new_options() {
        for name in ["syntax", "foldenable", "showmatch", "keyhint"] {
            assert_eq!(canonical_option_name(name), Some(name));
            assert_eq!(is_boolean_option(name), Some(true));
        }
        assert_eq!(canonical_option_name("fen"), Some("foldenable"));
        assert_eq!(canonical_option_name("sm"), Some("showmatch"));
        let mut opts = Options::default();
        let overrides = OptionsOverrides {
            syntax: Some(false),
            foldenable: Some(false),
            showmatch: Some(false),
            keyhint: Some(false),
            tabstop: Some(2),
            ..OptionsOverrides::default()
        };
        overrides.apply_to(&mut opts);
        assert!(!opts.syntax);
        assert!(!opts.foldenable);
        assert!(!opts.showmatch);
        assert!(!opts.keyhint);
        assert_eq!(opts.tabstop, 2);
        assert_eq!(overrides.to_pairs().len(), 5);
    }

    #[test]
    fn snapshot_accepts_new_and_legacy_missing_boolean_fields() {
        let json = r#"{
            "api_version":1,
            "leader":"<Space>",
            "timeoutlen":800,
            "extensions_dir":null,
            "options":{
                "number":true,"relativenumber":false,"ignorecase":true,"smartcase":true,
                "hlsearch":true,"wrapscan":true,"wrap":true,"tabstop":4,"shiftwidth":4,
                "expandtab":true,"autoindent":true,"scrolloff":2,"showmode":true,"ruler":true
            },
            "buffer_options":{},
            "window_options":{},
            "mappings":[{"mode":"normal","lhs":"<Leader>w","rhs":":w<CR>","recursive":false}]
        }"#;
        let config = parse_snapshot_bytes(json.as_bytes()).expect("legacy snapshot");
        assert!(config.options.syntax);
        assert!(config.options.foldenable);
        assert!(config.options.showmatch);
        assert!(config.options.keyhint);
        assert_eq!(config.timeoutlen, 800);
        assert_eq!(config.mappings.len(), 1);
        assert!(config.statusline.enabled);
        assert!(config
            .statusline
            .components
            .iter()
            .any(|component| component.id == "mode"));
    }

    #[test]
    fn default_statusline_has_segmented_components_and_validates_customization() {
        let statusline = StatuslineConfig::default();
        assert!(statusline.enabled);
        assert!(statusline.validate().is_ok());
        let ids: Vec<&str> = statusline
            .components
            .iter()
            .map(|component| component.id.as_str())
            .collect();
        for expected in [
            "mode",
            "filename",
            "path",
            "modified",
            "readonly",
            "directory",
            "terminal",
            "search",
            "selection",
            "filetype",
            "position",
            "progress",
            "encoding",
            "line_ending",
        ] {
            assert!(ids.contains(&expected), "missing {expected}");
        }
        let mut custom = statusline.clone();
        custom.component_separator = " | ".to_string();
        custom.theme.accent = "#ff8800".to_string();
        custom.components.push(StatuslineComponentConfig {
            id: "custom".to_string(),
            enabled: true,
            section: StatuslineSection::Right,
            icon: Some("*".to_string()),
            condition: StatuslineCondition {
                modes: vec!["normal".to_string()],
                buffer_kinds: vec!["file".to_string()],
                ..StatuslineCondition::default()
            },
            custom_text: Some("work".to_string()),
        });
        assert!(custom.validate().is_ok());
        assert_eq!(
            StatuslineColor::parse("#ff8800"),
            Some(StatuslineColor::Rgb(255, 136, 0))
        );
        custom.theme.accent = "not-a-color".to_string();
        assert!(custom.validate().is_err());
    }

    #[test]
    fn snapshot_parses_sdk_statusline_customization() {
        let json = r##"{
            "api_version":1,
            "leader":"<Space>",
            "timeoutlen":1000,
            "extensions_dir":null,
            "options":{
                "number":true,"relativenumber":true,"ignorecase":true,"smartcase":true,
                "hlsearch":true,"wrapscan":true,"wrap":true,"tabstop":4,"shiftwidth":4,
                "expandtab":true,"autoindent":true,"scrolloff":3,"showmode":true,"ruler":true,
                "syntax":true,"foldenable":true,"showmatch":true,"keyhint":true
            },
            "buffer_options":{},
            "window_options":{},
            "mappings":[],
            "statusline":{
                "enabled":true,
                "component_separator":" | ",
                "section_gap":"   ",
                "theme":{"accent":"#ff8800","muted":"gray","mode_colors":false,"inactive_dim":false},
                "components":[
                    {"id":"mode","enabled":true,"section":"left","icon":"*","condition":{"modes":[],"buffer_kinds":[],"only_if_modified":false,"only_if_readonly":false,"only_if_search_active":false,"only_if_selection":false},"custom_text":null},
                    {"id":"custom","enabled":true,"section":"right","icon":null,"condition":{"modes":["normal"],"buffer_kinds":["file"],"only_if_modified":true,"only_if_readonly":false,"only_if_search_active":false,"only_if_selection":false},"custom_text":"work"}
                ]
            }
        }"##;
        let config = parse_snapshot_bytes(json.as_bytes()).expect("statusline snapshot");
        assert_eq!(config.statusline.component_separator, " | ");
        assert_eq!(config.statusline.section_gap, "   ");
        assert_eq!(config.statusline.theme.accent, "#ff8800");
        assert!(!config.statusline.theme.mode_colors);
        assert_eq!(config.statusline.components.len(), 2);
        assert_eq!(config.statusline.components[1].id, "custom");
        assert_eq!(
            config.statusline.components[1].condition.modes,
            vec!["normal"]
        );
        assert!(config.statusline.components[1].condition.only_if_modified);
    }
}
