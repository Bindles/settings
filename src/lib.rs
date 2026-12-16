//! Layered settings with typed dot-path access and environment overrides,
//! shaped like the Ruby [`config`](https://github.com/rubyconfig/config) gem.
//!
//! Settings are always a JSON object. Layers are merged deeply (objects
//! recurse, arrays and scalars replace), values are read by dot path, and
//! environment variables can override nested keys with a prefix.
//!
//! ```
//! use settings::Settings;
//!
//! # fn main() -> Result<(), settings::SettingsError> {
//! let base = Settings::from_json_str(r#"{"database":{"host":"localhost","port":5432}}"#)?;
//! let local = Settings::from_json_str(r#"{"database":{"host":"db.internal"}}"#)?;
//! let mut config = base.with_layer(&local);
//!
//! assert_eq!(config.require::<String>("database.host")?, "db.internal");
//! assert_eq!(config.require::<u16>("database.port")?, 5432);
//!
//! config.apply_env(
//!     "APP_",
//!     [
//!         ("APP_DATABASE__POOL_SIZE", "16"),
//!         ("APP_FEATURE__ENABLED", "true"),
//!     ],
//! );
//! assert_eq!(config.require::<u64>("database.pool_size")?, 16);
//! assert!(config.require::<bool>("feature.enabled")?);
//! # Ok(())
//! # }
//! ```
//!
//! # Limits
//!
//! - Config files are JSON objects only. There is no TOML, YAML, INI, or
//!   dotenv parser in this crate.
//! - Environment variable names are lowercased with Unicode-aware
//!   `str::to_lowercase`; values are parsed as JSON when possible, otherwise
//!   kept as raw strings. Nested environment keys use a double underscore
//!   (`__`). An empty prefix matches every variable; [`Settings::apply_process_env`]
//!   skips process entries that are not valid Unicode instead of panicking.
//! - There is no file watching, schema validation, or automatic reload.
#![forbid(unsafe_code)]
#![warn(missing_docs)]

use std::fs;
use std::path::Path;

use serde::de::DeserializeOwned;
use serde_json::{Map, Value};
use thiserror::Error;

/// Errors returned by [`Settings`] operations.
#[derive(Debug, Error)]
pub enum SettingsError {
    /// Reading a settings file failed.
    #[error("settings I/O error: {0}")]
    Io(#[from] std::io::Error),
    /// JSON parsing failed.
    #[error("invalid settings JSON: {0}")]
    Json(String),
    /// A required setting does not exist.
    #[error("missing required setting `{0}`")]
    NotFound(String),
    /// A setting exists but cannot be deserialized into the requested type.
    #[error("invalid setting `{key}`: {message}")]
    Type {
        /// The requested dot path.
        key: String,
        /// Deserialization error text.
        message: String,
    },
    /// A dot path is empty or contains an empty segment, or the root is not an
    /// object.
    #[error("invalid setting key `{0}`")]
    InvalidKey(String),
}

/// Layered settings rooted at a JSON object.
#[derive(Debug, Clone, PartialEq)]
pub struct Settings {
    root: Value,
}

impl Default for Settings {
    fn default() -> Self {
        Self::new()
    }
}

impl Settings {
    /// Create empty settings (`{}`).
    pub fn new() -> Self {
        Self {
            root: Value::Object(Map::new()),
        }
    }

    /// Parse a JSON object string into settings.
    pub fn from_json_str(input: &str) -> Result<Self, SettingsError> {
        let value: Value =
            serde_json::from_str(input).map_err(|error| SettingsError::Json(error.to_string()))?;
        Self::from_value(value)
    }

    /// Read a JSON object file into settings.
    pub fn from_json_file(path: impl AsRef<Path>) -> Result<Self, SettingsError> {
        let text = fs::read_to_string(path)?;
        Self::from_json_str(&text)
    }

    /// Build settings from a JSON value whose root must be an object.
    pub fn from_value(value: Value) -> Result<Self, SettingsError> {
        if value.is_object() {
            Ok(Self { root: value })
        } else {
            Err(SettingsError::InvalidKey(
                "root must be an object".to_owned(),
            ))
        }
    }

    /// Deep-merge `other` into these settings. Objects recurse; arrays and
    /// scalars from `other` replace values in `self`.
    pub fn merge(&mut self, other: &Settings) {
        merge_values(&mut self.root, &other.root);
    }

    /// Return these settings with `other` merged on top.
    pub fn with_layer(mut self, other: &Settings) -> Self {
        self.merge(other);
        self
    }

    /// Apply variables that start with `prefix` as overrides.
    ///
    /// Names lose `prefix`, split on `__`, and each segment is lowercased with
    /// Unicode-aware `str::to_lowercase`. Single underscores stay inside a
    /// segment. An empty `prefix` matches every variable. Variables whose
    /// remainder is empty or has an empty segment are skipped. Values are
    /// parsed as JSON when possible, otherwise stored as raw strings.
    pub fn apply_env<I, K, V>(&mut self, prefix: &str, vars: I) -> &mut Self
    where
        I: IntoIterator<Item = (K, V)>,
        K: AsRef<str>,
        V: AsRef<str>,
    {
        for (name, value) in vars {
            let Some(rest) = name.as_ref().strip_prefix(prefix) else {
                continue;
            };
            let segments: Vec<String> = rest.split("__").map(str::to_lowercase).collect();
            if segments.iter().any(String::is_empty) {
                continue;
            }
            let raw = value.as_ref();
            let parsed = serde_json::from_str::<Value>(raw)
                .unwrap_or_else(|_| Value::String(raw.to_owned()));
            insert_path(&mut self.root, &segments, parsed);
        }
        self
    }

    /// Apply matching variables from the process environment.
    ///
    /// Entries whose name or value is not valid Unicode are skipped so this
    /// method never panics on non-UTF-8 process state.
    pub fn apply_process_env(&mut self, prefix: &str) -> &mut Self {
        let vars = std::env::vars_os().filter_map(|(name, value)| {
            Some((name.into_string().ok()?, value.into_string().ok()?))
        });
        self.apply_env(prefix, vars)
    }

    /// Read a value by dot path. Invalid paths and missing keys return `None`.
    pub fn get(&self, key: &str) -> Option<&Value> {
        let parts = split_path(key)?;
        let mut current = &self.root;
        for part in parts {
            let Value::Object(map) = current else {
                return None;
            };
            current = map.get(part)?;
        }
        Some(current)
    }

    /// Deserialize a value by dot path. A missing or invalid path returns
    /// `Ok(None)`; a value that cannot be deserialized returns
    /// [`SettingsError::Type`].
    pub fn get_typed<T: DeserializeOwned>(&self, key: &str) -> Result<Option<T>, SettingsError> {
        match self.get(key) {
            None => Ok(None),
            Some(value) => serde_json::from_value::<T>(value.clone())
                .map(Some)
                .map_err(|error| SettingsError::Type {
                    key: key.to_owned(),
                    message: error.to_string(),
                }),
        }
    }

    /// Deserialize a required value by dot path.
    pub fn require<T: DeserializeOwned>(&self, key: &str) -> Result<T, SettingsError> {
        match self.get(key) {
            None => Err(SettingsError::NotFound(key.to_owned())),
            Some(value) => {
                serde_json::from_value::<T>(value.clone()).map_err(|error| SettingsError::Type {
                    key: key.to_owned(),
                    message: error.to_string(),
                })
            }
        }
    }

    /// Set a value at a dot path, creating missing objects along the way.
    ///
    /// Intermediate non-object values are replaced with objects.
    pub fn set(&mut self, key: &str, value: Value) -> Result<(), SettingsError> {
        let parts = split_path(key)
            .ok_or_else(|| SettingsError::InvalidKey(key.to_owned()))?
            .into_iter()
            .map(str::to_owned)
            .collect::<Vec<_>>();
        insert_path(&mut self.root, &parts, value);
        Ok(())
    }

    /// Borrow the root JSON value.
    pub fn as_value(&self) -> &Value {
        &self.root
    }

    /// Consume the settings and return the root JSON value.
    pub fn into_value(self) -> Value {
        self.root
    }
}

fn split_path(key: &str) -> Option<Vec<&str>> {
    if key.is_empty() {
        return None;
    }
    let parts: Vec<&str> = key.split('.').collect();
    if parts.iter().any(|part| part.is_empty()) {
        None
    } else {
        Some(parts)
    }
}

fn merge_values(base: &mut Value, overlay: &Value) {
    match (base, overlay) {
        (Value::Object(base_map), Value::Object(overlay_map)) => {
            for (key, value) in overlay_map {
                match base_map.get_mut(key) {
                    Some(existing) => merge_values(existing, value),
                    None => {
                        base_map.insert(key.clone(), value.clone());
                    }
                }
            }
        }
        (base, overlay) => {
            *base = overlay.clone();
        }
    }
}

fn insert_path(root: &mut Value, parts: &[String], value: Value) {
    if parts.is_empty() {
        return;
    }
    if !root.is_object() {
        *root = Value::Object(Map::new());
    }
    let Value::Object(map) = root else {
        return;
    };
    if parts.len() == 1 {
        map.insert(parts[0].clone(), value);
        return;
    }
    let entry = map
        .entry(parts[0].clone())
        .or_insert_with(|| Value::Object(Map::new()));
    if !entry.is_object() {
        *entry = Value::Object(Map::new());
    }
    insert_path(entry, &parts[1..], value);
}
