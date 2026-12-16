# settings

[![CI](https://github.com/Bindles/settings/actions/workflows/ci.yml/badge.svg)](https://github.com/Bindles/settings/actions/workflows/ci.yml)

Layered settings with typed dot-path access and environment overrides.

**Ports:** the [`config`](https://github.com/rubyconfig/config) Ruby gem:
layered configuration, nested keys, and environment overrides.

Part of [#rustports](https://github.com/Bindles/bindles#rust-ports-rustports).

Online: [GitHub][port-repo] · [Docs][port-docs] ·
[How and why][port-blog] · [Map][port-map].

[port-repo]: https://github.com/Bindles/settings
[port-docs]: https://bindles-rust-ports-7k5h3q.freebuff.site/docs/settings
[port-blog]: https://bindles-rust-ports-7k5h3q.freebuff.site/blog/settings-how-and-why
[port-map]: https://github.com/Bindles/bindles#rust-ports-rustports

## Install

Not on crates.io yet. Use a git dependency:

```toml
[dependencies]
settings = { git = "https://github.com/Bindles/settings" }
```

Default dependencies: `serde`, `serde_json`, `thiserror`.

## Quick start

```rust
use settings::Settings;

fn main() -> Result<(), settings::SettingsError> {
    let base = Settings::from_json_str(
        r#"{"database":{"host":"localhost","port":5432}}"#,
    )?;
    let local = Settings::from_json_str(r#"{"database":{"host":"db.internal"}}"#)?;
    let mut config = base.with_layer(&local);

    assert_eq!(config.require::<String>("database.host")?, "db.internal");
    assert_eq!(config.require::<u16>("database.port")?, 5432);

    config.apply_env(
        "APP_",
        [
            ("APP_DATABASE__POOL_SIZE", "16"),
            ("APP_FEATURE__ENABLED", "true"),
        ],
    );
    assert_eq!(config.require::<u64>("database.pool_size")?, 16);
    assert!(config.require::<bool>("feature.enabled")?);
    Ok(())
}
```

## API

| Item | Purpose |
|---|---|
| `Settings::new()` / `Default` | Empty settings object `{}` |
| `Settings::from_json_str(input)` | Parse a JSON object string |
| `Settings::from_json_file(path)` | Read and parse a JSON object file |
| `Settings::from_value(value)` | Build from a JSON object value |
| `.merge(&other)` / `.with_layer(&other)` | Deep-merge another layer |
| `.apply_env(prefix, vars)` | Override nested keys from variables with a prefix |
| `.apply_process_env(prefix)` | Same over `std::env::vars()` |
| `.get(key)` | Borrow a value by dot path |
| `.get_typed::<T>(key)` | Deserialize a value; missing returns `Ok(None)` |
| `.require::<T>(key)` | Deserialize a required value; missing returns `NotFound` |
| `.set(key, value)` | Set a dot-path value, creating or replacing objects |
| `.as_value()` / `.into_value()` | Borrow or consume the root JSON object |
| `SettingsError` | `Io`, `Json`, `NotFound`, `Type`, `InvalidKey` |

## Behaviour notes and divergences

- The root is always a JSON object. A JSON array, scalar, or `null` root is
  rejected with `SettingsError::InvalidKey("root must be an object")`.
- Dot paths (`database.pool.max`) address nested keys. An empty path or one
  with an empty segment is rejected by `set` with `InvalidKey`; the read methods
  treat it as missing. `set` creates missing objects and replaces an
  intermediate scalar or array with an object. `get` returns `None` when an
  intermediate is not an object.
- Deep merge recurses when both sides are objects. Arrays and scalars from the
  later layer replace the earlier value. Keys only in the earlier layer stay.
- Environment variables keep only names starting with the prefix (case
  sensitive), drop the prefix, split on `__`, and lowercase each segment with
  Unicode-aware `to_lowercase`. Single underscores stay in a segment
  (`APP_LOG_LEVEL` -> `log_level`). An empty prefix matches every variable.
  Variables with an empty segment (including the bare prefix) are skipped.
  Values are parsed as JSON when valid (`true`, `123`, `"text"`, `[1,2]`,
  `{"x":1}`); otherwise the raw text is stored as a string, including the empty
  string. Later variables win and overrides apply over existing layers.
- `apply_process_env` reads `vars_os` and skips entries whose name or value is
  not valid Unicode, so non-UTF-8 process environments cannot panic the call.
- Typed reads deserialize with `serde`. Missing keys return `Ok(None)` for
  `get_typed` and `SettingsError::NotFound` for `require`; a wrong type returns
  `SettingsError::Type { key, message }`.
- File errors return `SettingsError::Io`; malformed JSON returns `Json`; a
  non-object root returns `InvalidKey("root must be an object")`. Typed getters
  clone the selected value before deserializing, so settings are never mutated
  by a failed read.
- Limits: JSON files only (no TOML, YAML, INI or dotenv parser), no file
  watching, no schema validation, and no automatic reload. `apply_process_env`
  reads the process environment; tests use explicit iterators instead of
  mutating global process state.

See `tests/settings.rs` for coverage of parsing, deep merge, dot paths, typed
reads, environment overrides, error values and file I/O.

## Tests

```sh
cargo fmt --all -- --check
cargo clippy --all-targets --all-features -- -D warnings
cargo test --all-features
```

## License

MIT. See [LICENSE](LICENSE).
