use serde::Deserialize;
use serde_json::json;
use settings::{Settings, SettingsError};

fn sample() -> Settings {
    Settings::from_json_str(
        r#"{
            "app": {"name": "demo", "port": 8080, "debug": false},
            "database": {"host": "localhost", "port": 5432, "pool": {"min": 1, "max": 5}},
            "tags": ["a", "b"],
            "servers": [{"host": "one"}, {"host": "two"}]
        }"#,
    )
    .expect("sample JSON is valid")
}

#[derive(Debug, Deserialize, PartialEq)]
struct Database {
    host: String,
    port: u16,
}

#[test]
fn new_and_default_are_empty_objects() {
    let fresh = Settings::new();
    let default = Settings::default();
    assert_eq!(fresh, default);
    assert_eq!(fresh.as_value(), &json!({}));
    assert_eq!(fresh.into_value(), json!({}));
    assert_eq!(default.get("missing"), None);
}

#[test]
fn parse_json_object_and_values() {
    let settings = sample();
    assert_eq!(settings.get("app.name"), Some(&json!("demo")));
    assert_eq!(settings.get("database.pool.max"), Some(&json!(5)));
    assert_eq!(settings.get("tags"), Some(&json!(["a", "b"])));
    assert_eq!(settings.get("servers[0]"), None);
    assert_eq!(settings.get("app.missing"), None);
    assert_eq!(settings.get("app.name.extra"), None);
}

#[test]
fn json_errors_and_non_object_roots() {
    let syntax = Settings::from_json_str("{not json").expect_err("syntax error");
    assert!(matches!(syntax, SettingsError::Json(_)));
    assert!(syntax.to_string().contains("invalid settings JSON"));

    let array = Settings::from_json_str("[1,2]").expect_err("array root rejected");
    match array {
        SettingsError::InvalidKey(message) => assert_eq!(message, "root must be an object"),
        other => panic!("unexpected error: {other}"),
    }
    assert!(matches!(
        Settings::from_value(json!("text")).expect_err("scalar root rejected"),
        SettingsError::InvalidKey(message) if message == "root must be an object"
    ));
}

#[test]
fn from_value_accepts_object() {
    let settings = Settings::from_value(json!({"a": {"b": 1}})).expect("object root");
    assert_eq!(settings.get("a.b"), Some(&json!(1)));
    assert_eq!(settings.as_value(), &json!({"a": {"b": 1}}));
}

#[test]
fn json_file_roundtrip_and_missing_file() {
    let dir = std::env::temp_dir().join(format!(
        "settings-test-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("config.json");
    std::fs::write(&path, r#"{"service":{"name":"api","retries":3}}"#).expect("write");

    let settings = Settings::from_json_file(&path).expect("read config");
    assert_eq!(settings.require::<String>("service.name").unwrap(), "api");
    assert_eq!(settings.require::<u8>("service.retries").unwrap(), 3);

    let missing = Settings::from_json_file(dir.join("missing.json")).expect_err("missing file");
    assert!(matches!(missing, SettingsError::Io(_)));
    let _ = std::fs::remove_dir_all(&dir);
}

#[test]
fn invalid_paths_are_missing_for_reads() {
    let settings = sample();
    for key in ["", ".app", "app.", "app..name", "app.name."] {
        assert_eq!(settings.get(key), None, "get({key:?})");
        assert_eq!(
            settings.get_typed::<String>(key).unwrap(),
            None,
            "typed({key:?})"
        );
        assert!(matches!(
            settings.require::<String>(key),
            Err(SettingsError::NotFound(found)) if found == key
        ));
    }
}

#[test]
fn get_stops_at_non_object_intermediate() {
    let settings = Settings::from_json_str(r#"{"a": 5, "b": {"c": 1}}"#).unwrap();
    assert_eq!(settings.get("a.b"), None);
    assert_eq!(settings.get("a.b.c"), None);
    assert_eq!(settings.get("b.c"), Some(&json!(1)));
    assert_eq!(settings.get("b"), Some(&json!({"c": 1})));
}

#[test]
fn set_creates_and_replaces_intermediates() {
    let mut settings = Settings::new();
    settings.set("database.host", json!("localhost")).unwrap();
    settings.set("database.pool.min", json!(2)).unwrap();
    settings.set("database.pool.max", json!(8)).unwrap();
    assert_eq!(
        settings.as_value(),
        &json!({"database": {"host": "localhost", "pool": {"min": 2, "max": 8}}})
    );

    settings.set("database.pool", json!("flat")).unwrap();
    settings.set("database.pool.size", json!(4)).unwrap();
    assert_eq!(settings.get("database.pool.size"), Some(&json!(4)));

    settings.set("top", json!(true)).unwrap();
    assert_eq!(settings.get("top"), Some(&json!(true)));
}

#[test]
fn set_rejects_invalid_paths() {
    let mut settings = Settings::new();
    for key in ["", ".a", "a.", "a..b", "a.b."] {
        assert!(matches!(
            settings.set(key, json!(1)).expect_err("invalid key"),
            SettingsError::InvalidKey(found) if found == key
        ));
    }
    assert_eq!(settings.as_value(), &json!({}));
}

#[test]
fn merge_deep_merges_objects_and_replaces_scalars_and_arrays() {
    let mut base = Settings::from_json_str(
        r#"{
            "app": {"name": "demo", "debug": false, "limits": {"rps": 10}},
            "tags": ["a", "b"],
            "keep": "yes"
        }"#,
    )
    .unwrap();
    let overlay = Settings::from_json_str(
        r#"{
            "app": {"debug": true, "limits": {"burst": 20}},
            "tags": ["c"],
            "extra": {"nested": {"x": 1}}
        }"#,
    )
    .unwrap();

    base.merge(&overlay);
    assert_eq!(base.get("app.name"), Some(&json!("demo")));
    assert_eq!(base.get("app.debug"), Some(&json!(true)));
    assert_eq!(base.get("app.limits.rps"), Some(&json!(10)));
    assert_eq!(base.get("app.limits.burst"), Some(&json!(20)));
    assert_eq!(base.get("tags"), Some(&json!(["c"])));
    assert_eq!(base.get("keep"), Some(&json!("yes")));
    assert_eq!(base.get("extra.nested.x"), Some(&json!(1)));
}

#[test]
fn with_layer_returns_merged_copy() {
    let base = sample();
    let overlay = Settings::from_json_str(r#"{"app":{"port":9090}}"#).unwrap();
    let merged = base.clone().with_layer(&overlay);
    assert_eq!(merged.get("app.port"), Some(&json!(9090)));
    assert_eq!(merged.get("database.host"), Some(&json!("localhost")));
    assert_eq!(base.get("app.port"), Some(&json!(8080)));
}

#[test]
fn typed_getters_and_require() {
    let settings = sample();
    assert_eq!(
        settings.get_typed::<bool>("app.debug").unwrap(),
        Some(false)
    );
    assert_eq!(
        settings.get_typed::<u16>("database.port").unwrap(),
        Some(5432)
    );
    assert_eq!(
        settings.get_typed::<String>("app.name").unwrap(),
        Some("demo".to_owned())
    );
    assert_eq!(
        settings.get_typed::<Vec<String>>("tags").unwrap(),
        Some(vec!["a".to_owned(), "b".to_owned()])
    );

    let db: Database = settings.require("database").unwrap();
    assert_eq!(
        db,
        Database {
            host: "localhost".to_owned(),
            port: 5432
        }
    );
}

#[test]
fn typed_missing_and_type_errors() {
    let settings = sample();
    assert_eq!(settings.get_typed::<String>("missing").unwrap(), None);
    let err = settings
        .get_typed::<u16>("app.name")
        .expect_err("string is not u16");
    match &err {
        SettingsError::Type { key, message } => {
            assert_eq!(key, "app.name");
            assert!(!message.is_empty());
        }
        other => panic!("unexpected error: {other}"),
    }
    assert!(err.to_string().contains("invalid setting `app.name`"));

    let missing = settings
        .require::<String>("database.password")
        .expect_err("missing");
    assert!(matches!(
        missing,
        SettingsError::NotFound(path) if path == "database.password"
    ));
    let invalid = settings
        .require::<u16>("database.host")
        .expect_err("wrong type");
    assert!(matches!(invalid, SettingsError::Type { key, .. } if key == "database.host"));
}

#[test]
fn env_overrides_prefix_nesting_case_and_json_values() {
    let mut settings = sample();
    settings.apply_env(
        "APP_",
        [
            ("APP_APP__NAME", "\"from-env\""),
            ("APP_APP__PORT", "9090"),
            ("APP_APP__DEBUG", "true"),
            ("APP_DATABASE__POOL__MAX", "12"),
            ("APP_LOG_LEVEL", "debug"),
            ("APP_FEATURE__FLAGS", "[1,2,3]"),
            ("APP_FEATURE__OPTIONS", "{\"x\":1}"),
            ("APP_FEATURE__NOTHING", "null"),
            ("APP_ADMIN__QUOTA", ""),
            ("APP_SOMETHING__WEIRD", "hello world"),
        ],
    );

    assert_eq!(settings.get("app.name"), Some(&json!("from-env")));
    assert_eq!(settings.get("app.port"), Some(&json!(9090)));
    assert_eq!(settings.get("app.debug"), Some(&json!(true)));
    assert_eq!(settings.get("database.pool.max"), Some(&json!(12)));
    assert_eq!(settings.get("log_level"), Some(&json!("debug")));
    assert_eq!(settings.get("feature.flags"), Some(&json!([1, 2, 3])));
    assert_eq!(settings.get("feature.options"), Some(&json!({"x": 1})));
    assert_eq!(settings.get("feature.nothing"), Some(&json!(null)));
    assert_eq!(settings.get("admin.quota"), Some(&json!("")));
    assert_eq!(settings.get("something.weird"), Some(&json!("hello world")));
    assert_eq!(settings.get("app.missing"), None);
}

#[test]
fn env_skips_non_prefix_bare_prefix_and_empty_segments() {
    let mut settings = Settings::from_json_str(r#"{"keep":1}"#).unwrap();
    settings.apply_env(
        "APP_",
        [
            ("OTHER_KEY", "1"),
            ("APP_", "2"),
            ("APP___FOO", "3"),
            ("APP_GOOD__VALUE", "4"),
        ],
    );
    assert_eq!(settings.get("keep"), Some(&json!(1)));
    assert_eq!(settings.get("good.value"), Some(&json!(4)));
    assert_eq!(settings.get("_foo"), None);
    assert_eq!(settings.get("foo"), None);
    assert_eq!(settings.get("other_key"), None);
}

#[test]
fn env_later_values_win_and_chain_returns_mut_self() {
    let mut settings = Settings::from_json_str(r#"{"db":{"url":"old"}}"#).unwrap();
    let returned = settings.apply_env(
        "APP_",
        [
            ("APP_DB__URL", "first"),
            ("APP_DB__URL", "second"),
            ("APP_DB__MODE", "strict"),
        ],
    );
    assert_eq!(returned.get("db.url"), Some(&json!("second")));
    assert_eq!(returned.get("db.mode"), Some(&json!("strict")));
    returned.set("db.url", json!("set")).unwrap();
    assert_eq!(settings.get("db.url"), Some(&json!("set")));
}

#[test]
fn env_empty_prefix_applies_all_variables_and_skips_bad_segments() {
    let mut settings = Settings::new();
    settings.apply_env(
        "",
        [
            ("DATABASE__HOST", "db.local"),
            ("FLAG", "true"),
            ("BAD__", "2"),
            ("__LEADING", "3"),
        ],
    );
    assert_eq!(settings.get("database.host"), Some(&json!("db.local")));
    assert_eq!(settings.get("flag"), Some(&json!(true)));
    assert_eq!(settings.get("bad"), None);
    assert_eq!(settings.get("leading"), None);
}

#[test]
fn invalid_json_file_and_process_env_with_absent_prefix() {
    let dir = std::env::temp_dir().join(format!(
        "settings-bad-{}-{}",
        std::process::id(),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&dir).expect("temp dir");
    let path = dir.join("broken.json");
    std::fs::write(&path, "{broken").expect("write");
    let error = Settings::from_json_file(&path).expect_err("invalid JSON");
    assert!(matches!(error, SettingsError::Json(_)));
    let _ = std::fs::remove_dir_all(&dir);

    let mut settings = Settings::from_json_str(r#"{"keep":1}"#).unwrap();
    settings.apply_process_env("RP_SETTINGS_NO_SUCH_PREFIX_9F3A__");
    assert_eq!(settings, Settings::from_json_str(r#"{"keep":1}"#).unwrap());
}

#[test]
fn error_display_and_error_trait() {
    let errors = [
        SettingsError::Json("bad".to_owned()),
        SettingsError::NotFound("x".to_owned()),
        SettingsError::Type {
            key: "x".to_owned(),
            message: "oops".to_owned(),
        },
        SettingsError::InvalidKey("a..b".to_owned()),
    ];
    assert_eq!(errors[0].to_string(), "invalid settings JSON: bad");
    assert_eq!(errors[1].to_string(), "missing required setting `x`");
    assert_eq!(errors[2].to_string(), "invalid setting `x`: oops");
    assert_eq!(errors[3].to_string(), "invalid setting key `a..b`");
    let _: &dyn std::error::Error = &errors[0];
}
