use super::*;

fn base() -> String {
    r#"{"public_origin":"https://relay.example.com","token":"tok-one-0123456789012345678901234567","admin_token":"adm-one-0123456789012345678901234567"}"#
        .to_string()
}

fn no_env(_: &str) -> Option<String> {
    None
}

fn parse(text: &str) -> Result<Config, ConfigError> {
    parse_config(text, &no_env)
}

fn error_text(result: Result<Config, ConfigError>) -> String {
    match result {
        Ok(_) => panic!("expected a validation error"),
        Err(error) => error.to_string(),
    }
}

#[test]
fn defaults_fill_in_missing_fields() {
    let cfg = parse(&base()).expect("minimal config parses");
    assert_eq!(cfg.listen, "0.0.0.0:8080".parse::<SocketAddr>().unwrap());
    assert_eq!(cfg.assets_dir, PathBuf::from("/assets"));
    assert_eq!(cfg.state_dir, PathBuf::from("/data"));
    assert_eq!(cfg.max_connections, 32);
    assert_eq!(cfg.approval_ttl_s, 90);
    assert!(cfg.turn.is_none());
    assert!(cfg.ntfy.is_none());
    assert!(cfg.trusted_proxy_cidrs.is_empty());
}

#[test]
fn public_origin_is_canonicalised() {
    let text = base().replace(
        "https://relay.example.com",
        "wss://Relay.Example.com:443/some/path",
    );
    let cfg = parse(&text).expect("wss origin is accepted");
    assert_eq!(cfg.public_origin, "https://relay.example.com");
}

#[test]
fn plain_http_origin_needs_loopback() {
    let text = base().replace("https://relay.example.com", "http://relay.example.com");
    assert!(error_text(parse(&text)).starts_with("public_origin:"));
    let local = base().replace("https://relay.example.com", "http://127.0.0.1:8080");
    assert_eq!(
        parse(&local).unwrap().public_origin,
        "http://127.0.0.1:8080"
    );
}

#[test]
fn missing_public_origin_names_the_field() {
    let text = r#"{"token":"a","admin_token":"b"}"#;
    assert!(error_text(parse(text)).starts_with("public_origin:"));
}

#[test]
fn unknown_field_is_an_error() {
    let text = base().replace('{', r#"{"bogus_field":1,"#);
    assert!(error_text(parse(&text)).contains("bogus_field"));
}

#[test]
fn env_overrides_both_secrets() {
    let env = |name: &str| match name {
        ENV_TOKEN => Some("env-token-0123456789012345678901234567".to_string()),
        ENV_ADMIN_TOKEN => Some("env-admin-0123456789012345678901234567".to_string()),
        _ => None,
    };
    let cfg = parse_config(&base(), &env).unwrap();
    assert_eq!(cfg.token.expose(), "env-token-0123456789012345678901234567");
    assert_eq!(
        cfg.admin_token.expose(),
        "env-admin-0123456789012345678901234567"
    );
}

#[test]
fn empty_env_secret_is_refused_by_name() {
    let env = |name: &str| (name == ENV_TOKEN).then(String::new);
    let message = error_text(parse_config(&base(), &env));
    assert!(message.contains(ENV_TOKEN), "{message}");
}

#[test]
fn a_secret_below_the_minimum_length_is_refused_by_field() {
    let short = base().replace("tok-one-0123456789012345678901234567", "short");
    let message = error_text(parse(&short));
    assert!(message.starts_with("token:"), "{message}");
    assert!(message.contains(&MIN_SECRET_BYTES.to_string()), "{message}");
}

#[test]
fn missing_token_names_the_field() {
    let text = r#"{"public_origin":"https://relay.example.com","admin_token":"adm"}"#;
    assert!(error_text(parse(text)).starts_with("token:"));
}

#[test]
fn debug_output_never_shows_secrets() {
    let cfg = parse(&base()).unwrap();
    let shown = format!("{cfg:?}");
    assert!(
        !shown.contains("tok-one-0123456789012345678901234567"),
        "{shown}"
    );
    assert!(
        !shown.contains("adm-one-0123456789012345678901234567"),
        "{shown}"
    );
}

#[test]
fn approval_ttl_range_is_enforced() {
    let low = base().replace('{', r#"{"approval_ttl_s":29,"#);
    let high = base().replace('{', r#"{"approval_ttl_s":121,"#);
    assert!(error_text(parse(&low)).starts_with("approval_ttl_s:"));
    assert!(error_text(parse(&high)).starts_with("approval_ttl_s:"));
    let edge = base().replace('{', r#"{"approval_ttl_s":120,"#);
    assert_eq!(parse(&edge).unwrap().approval_ttl_s, 120);
}

#[test]
fn max_connections_must_be_positive() {
    let text = base().replace('{', r#"{"max_connections":0,"#);
    assert!(error_text(parse(&text)).starts_with("max_connections:"));
}

#[test]
fn bad_listen_names_the_field() {
    let text = base().replace('{', r#"{"listen":"not-an-address","#);
    assert!(error_text(parse(&text)).starts_with("listen:"));
}

#[test]
fn bad_trusted_proxy_cidr_names_the_field() {
    let text = base().replace('{', r#"{"trusted_proxy_cidrs":["10.0.0.1"],"#);
    assert!(error_text(parse(&text)).starts_with("trusted_proxy_cidrs:"));
    let good = base().replace('{', r#"{"trusted_proxy_cidrs":["10.0.0.0/8","fd00::/8"],"#);
    assert_eq!(parse(&good).unwrap().trusted_proxy_cidrs.len(), 2);
}

#[test]
fn turn_secret_needs_32_bytes() {
    let short = base().replace(
        '{',
        r#"{"turn":{"host":"turn.example.com","secret":"short"},"#,
    );
    assert!(error_text(parse(&short)).starts_with("turn.secret:"));
    let long = "x".repeat(32);
    let ok = base().replace(
        '{',
        &format!(r#"{{"turn":{{"host":"turn.example.com","secret":"{long}"}},"#),
    );
    let cfg = parse(&ok).unwrap();
    let turn = cfg.turn.expect("turn parsed");
    assert_eq!(turn.ttl_s, 21_600);
    assert_eq!(turn.host, "turn.example.com");
}

#[test]
fn turn_ttl_range_is_enforced() {
    let secret = "y".repeat(32);
    let text = base().replace(
        '{',
        &format!(r#"{{"turn":{{"host":"t.example.com","secret":"{secret}","ttl_s":299}},"#),
    );
    assert!(error_text(parse(&text)).starts_with("turn.ttl_s:"));
}

#[test]
fn ntfy_block_parses_and_validates() {
    let text = base().replace(
        '{',
        r#"{"ntfy":{"url":"https://ntfy.example.com","topic":"bp","token":"nt-1"},"#,
    );
    let cfg = parse(&text).unwrap();
    let ntfy = cfg.ntfy.expect("ntfy parsed");
    assert_eq!(ntfy.topic, "bp");
    assert_eq!(ntfy.token.as_ref().map(Secret::expose), Some("nt-1"));
    let bad = base().replace('{', r#"{"ntfy":{"url":"ftp://x","topic":"bp"},"#);
    assert!(error_text(parse(&bad)).starts_with("ntfy.url:"));
}

#[test]
fn empty_assets_dir_is_refused() {
    let text = base().replace('{', r#"{"assets_dir":"  ","#);
    assert!(error_text(parse(&text)).starts_with("assets_dir:"));
}

#[test]
fn load_config_reports_a_missing_file_with_its_path() {
    let missing = Path::new("definitely-missing-relay.json");
    let message = match load_config(missing) {
        Ok(_) => panic!("missing file must fail"),
        Err(error) => error.to_string(),
    };
    assert!(
        message.contains("definitely-missing-relay.json"),
        "{message}"
    );
}
