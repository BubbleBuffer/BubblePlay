//! `relay.json`: loading, validation and the environment overrides for the two bearer secrets.
//!
//! Every validation error names the field it is about. Secrets are wrapped in [`Secret`], whose
//! `Debug` output is redacted, so a `Config` can be logged without leaking tokens.

use std::fmt;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};

use bp_device_key::relay_origin;
use bp_relay_core::gate::{GATE_HOLD_MS, GateConfig, NtfyConfig, RateLimit};
use bp_relay_core::limits::MIN_SECRET_BYTES;
use bp_relay_core::relay::{CoreConfig, TurnConfig};
use ipnet::IpNet;
use serde::Deserialize;
use url::Url;

pub const DEFAULT_LISTEN: &str = "0.0.0.0:8080";
pub const DEFAULT_ASSETS_DIR: &str = "/assets";
pub const DEFAULT_STATE_DIR: &str = "/data";
pub const DEFAULT_MAX_CONNECTIONS: u32 = bp_relay_core::relay::DEFAULT_MAX_CONNECTIONS as u32;
pub const DEFAULT_APPROVAL_TTL_S: u32 = 90;
pub const DEFAULT_TURN_TTL_S: u32 = 21_600;
pub const ENV_TOKEN: &str = "BP_RELAY_TOKEN";
pub const ENV_ADMIN_TOKEN: &str = "BP_RELAY_ADMIN_TOKEN";

/// A bearer secret. `Debug` never prints the value.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(String);

impl Secret {
    pub fn new(value: impl Into<String>) -> Self {
        Self(value.into())
    }

    pub fn expose(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for Secret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Secret(<redacted>)")
    }
}

/// TURN credential issuance. Optional in `relay.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Turn {
    pub host: String,
    pub secret: Secret,
    pub ttl_s: u32,
}

/// ntfy push settings for approval requests. Optional in `relay.json`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ntfy {
    pub url: String,
    pub topic: String,
    pub token: Option<Secret>,
}

/// The ntfy and auth-failure budgets, each with a default that `Budgets::default()` returns.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Budgets {
    pub ntfy_publish_limit: u32,
    pub ntfy_publish_window_s: u32,
    pub ntfy_prefix_limit: u32,
    pub auth_failure_limit: u32,
    pub auth_failure_window_s: u32,
}

impl Default for Budgets {
    fn default() -> Self {
        Budgets {
            ntfy_publish_limit: 30,
            ntfy_publish_window_s: 600,
            ntfy_prefix_limit: 2,
            auth_failure_limit: 5,
            auth_failure_window_s: 600,
        }
    }
}

/// The validated relay configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub public_origin: String,
    pub listen: SocketAddr,
    pub assets_dir: PathBuf,
    pub state_dir: PathBuf,
    pub token: Secret,
    pub admin_token: Secret,
    pub max_connections: u32,
    pub budgets: Budgets,

    pub turn: Option<Turn>,
    pub ntfy: Option<Ntfy>,
    pub approval_ttl_s: u32,
    pub trusted_proxy_cidrs: Vec<IpNet>,
    /// How long the gate holds an unapproved navigation. Not read from relay.json: it is always
    /// `GATE_HOLD_MS` there, and tests shorten it. The gate clamps it to `1..=GATE_HOLD_MS`.
    pub gate_hold_ms: u64,
}

#[derive(Debug)]
pub enum ConfigError {
    Read {
        path: PathBuf,
        source: std::io::Error,
    },
    Parse(String),
    Invalid {
        field: String,
        reason: String,
    },
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read { path, source } => write!(f, "cannot read {}: {source}", path.display()),
            Self::Parse(message) => write!(f, "relay.json: {message}"),
            Self::Invalid { field, reason } => write!(f, "{field}: {reason}"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    /// The core's settings: tokens, connection cap and TURN.
    pub fn core_config(&self) -> CoreConfig {
        let mut core = CoreConfig::new(self.public_origin.clone(), self.token.expose());
        core.max_connections = self.max_connections as usize;
        core.turn = self.turn.as_ref().map(|turn| TurnConfig {
            host: turn.host.clone(),
            secret: turn.secret.expose().to_string(),
            ttl_s: u64::from(turn.ttl_s),
        });
        core
    }

    /// The gate's settings: approval lifetime, ntfy and the ntfy and auth-failure budgets.
    pub fn gate_config(&self) -> GateConfig {
        let rate = |limit, window_s: u32| RateLimit {
            limit,
            window_ms: u64::from(window_s) * 1000,
        };
        GateConfig {
            public_origin: self.public_origin.clone(),
            approval_ttl_secs: u64::from(self.approval_ttl_s),
            ntfy_rate: rate(
                self.budgets.ntfy_publish_limit,
                self.budgets.ntfy_publish_window_s,
            ),
            ntfy_prefix_limit: self.budgets.ntfy_prefix_limit,
            auth_failure_rate: rate(
                self.budgets.auth_failure_limit,
                self.budgets.auth_failure_window_s,
            ),
            ntfy: self.ntfy.as_ref().map(|ntfy| NtfyConfig {
                url: ntfy.url.clone(),
                topic: ntfy.topic.clone(),
                token: ntfy.token.as_ref().map(|t| t.expose().to_string()),
            }),
        }
    }
}

fn parse_budgets(raw: &RawConfig) -> Result<Budgets, ConfigError> {
    let defaults = Budgets::default();
    Ok(Budgets {
        ntfy_publish_limit: positive(
            "ntfy_publish_limit",
            raw.ntfy_publish_limit,
            defaults.ntfy_publish_limit,
        )?,
        ntfy_publish_window_s: positive(
            "ntfy_publish_window_s",
            raw.ntfy_publish_window_s,
            defaults.ntfy_publish_window_s,
        )?,
        ntfy_prefix_limit: positive(
            "ntfy_prefix_limit",
            raw.ntfy_prefix_limit,
            defaults.ntfy_prefix_limit,
        )?,
        auth_failure_limit: positive(
            "auth_failure_limit",
            raw.auth_failure_limit,
            defaults.auth_failure_limit,
        )?,
        auth_failure_window_s: positive(
            "auth_failure_window_s",
            raw.auth_failure_window_s,
            defaults.auth_failure_window_s,
        )?,
    })
}

fn positive(field: &str, value: Option<u32>, default: u32) -> Result<u32, ConfigError> {
    value
        .filter(|v| *v > 0)
        .or_else(|| value.is_none().then_some(default))
        .ok_or_else(|| invalid(field, "must be at least 1"))
}

fn invalid(field: &str, reason: impl Into<String>) -> ConfigError {
    ConfigError::Invalid {
        field: field.to_string(),
        reason: reason.into(),
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawConfig {
    public_origin: Option<String>,
    listen: Option<String>,
    assets_dir: Option<String>,
    state_dir: Option<String>,
    token: Option<String>,
    admin_token: Option<String>,
    max_connections: Option<u32>,
    ntfy_publish_limit: Option<u32>,
    ntfy_publish_window_s: Option<u32>,
    ntfy_prefix_limit: Option<u32>,
    auth_failure_limit: Option<u32>,
    auth_failure_window_s: Option<u32>,

    turn: Option<RawTurn>,
    ntfy: Option<RawNtfy>,
    approval_ttl_s: Option<u32>,
    trusted_proxy_cidrs: Option<Vec<String>>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTurn {
    host: Option<String>,
    secret: Option<String>,
    ttl_s: Option<u32>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawNtfy {
    url: Option<String>,
    topic: Option<String>,
    token: Option<String>,
}

/// Reads `path` and validates it. The two secrets may be overridden by `BP_RELAY_TOKEN` and
/// `BP_RELAY_ADMIN_TOKEN` in the process environment.
pub fn load_config(path: &Path) -> Result<Config, ConfigError> {
    let text = std::fs::read_to_string(path).map_err(|source| ConfigError::Read {
        path: path.to_path_buf(),
        source,
    })?;
    parse_config(&text, &|name: &str| std::env::var(name).ok())
}

/// Parses and validates relay.json text. `env` looks up environment variables, so tests can
/// supply their own.
pub fn parse_config(
    text: &str,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Config, ConfigError> {
    let raw: RawConfig =
        serde_json::from_str(text).map_err(|e| ConfigError::Parse(e.to_string()))?;

    let public_origin = canonical_public_origin(
        raw.public_origin
            .as_deref()
            .ok_or_else(|| invalid("public_origin", "is required"))?,
    )?;

    let listen_text = raw.listen.unwrap_or_else(|| DEFAULT_LISTEN.to_string());
    let listen: SocketAddr = listen_text.parse().map_err(|_| {
        invalid(
            "listen",
            "must be an IP address and a port, such as 0.0.0.0:8080",
        )
    })?;

    let assets_dir = non_empty_path("assets_dir", raw.assets_dir, DEFAULT_ASSETS_DIR)?;
    let state_dir = non_empty_path("state_dir", raw.state_dir, DEFAULT_STATE_DIR)?;

    let token = secret_field("token", ENV_TOKEN, raw.token, env)?;
    let admin_token = secret_field("admin_token", ENV_ADMIN_TOKEN, raw.admin_token, env)?;

    let max_connections = raw.max_connections.unwrap_or(DEFAULT_MAX_CONNECTIONS);
    if max_connections == 0 {
        return Err(invalid("max_connections", "must be at least 1"));
    }

    let budgets = parse_budgets(&raw)?;

    let approval_ttl_s = raw.approval_ttl_s.unwrap_or(DEFAULT_APPROVAL_TTL_S);
    if !(30..=120).contains(&approval_ttl_s) {
        return Err(invalid("approval_ttl_s", "must be 30..120 seconds"));
    }

    let mut trusted_proxy_cidrs = Vec::new();
    for entry in raw.trusted_proxy_cidrs.unwrap_or_default() {
        let network: IpNet = entry.parse().map_err(|_| {
            invalid(
                "trusted_proxy_cidrs",
                format!("'{entry}' is not a CIDR range"),
            )
        })?;
        trusted_proxy_cidrs.push(network);
    }

    let turn = raw.turn.map(parse_turn).transpose()?;
    let ntfy = raw.ntfy.map(parse_ntfy).transpose()?;

    Ok(Config {
        public_origin,
        listen,
        assets_dir,
        state_dir,
        token,
        admin_token,
        max_connections,
        budgets,

        turn,
        ntfy,
        approval_ttl_s,
        trusted_proxy_cidrs,
        gate_hold_ms: GATE_HOLD_MS,
    })
}

/// Canonical origin via the shared device-key helper. Plain http is allowed only for loopback
/// hosts, as in the Go relay.
fn canonical_public_origin(input: &str) -> Result<String, ConfigError> {
    let origin = relay_origin(input).ok_or_else(|| {
        invalid(
            "public_origin",
            "must be a URL with an http, https, ws or wss scheme and a host, without credentials",
        )
    })?;
    let url = Url::parse(&origin).map_err(|_| invalid("public_origin", "is not a valid URL"))?;
    if url.scheme() == "https" {
        return Ok(origin);
    }
    let loopback = match url.host() {
        Some(url::Host::Domain(name)) => name == "localhost",
        Some(url::Host::Ipv4(ip)) => ip.is_loopback(),
        Some(url::Host::Ipv6(ip)) => ip.is_loopback(),
        None => false,
    };
    if loopback {
        Ok(origin)
    } else {
        Err(invalid(
            "public_origin",
            "must be an https origin; plain http is allowed only for loopback hosts",
        ))
    }
}

fn non_empty_path(
    field: &str,
    value: Option<String>,
    default: &str,
) -> Result<PathBuf, ConfigError> {
    let value = value.unwrap_or_else(|| default.to_string());
    if value.trim().is_empty() {
        return Err(invalid(field, "must not be empty"));
    }
    Ok(PathBuf::from(value))
}

/// The environment variable wins over the file. Neither source may be empty.
fn secret_field(
    field: &str,
    env_name: &str,
    file_value: Option<String>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Result<Secret, ConfigError> {
    if let Some(value) = env(env_name) {
        if value.len() < MIN_SECRET_BYTES {
            return Err(invalid(env_name, too_short()));
        }
        return Ok(Secret::new(value));
    }
    match file_value {
        None => Err(invalid(
            field,
            format!("is required; set it in relay.json or in {env_name}"),
        )),
        Some(value) if value.len() < MIN_SECRET_BYTES => Err(invalid(field, too_short())),
        Some(value) => Ok(Secret::new(value)),
    }
}

fn too_short() -> String {
    format!("must be at least {MIN_SECRET_BYTES} bytes")
}

fn parse_turn(raw: RawTurn) -> Result<Turn, ConfigError> {
    let host = raw
        .host
        .ok_or_else(|| invalid("turn.host", "is required when turn is set"))?;
    if host.trim().is_empty() {
        return Err(invalid("turn.host", "must not be empty"));
    }
    let secret = raw
        .secret
        .ok_or_else(|| invalid("turn.secret", "is required when turn is set"))?;
    if secret.len() < MIN_SECRET_BYTES {
        return Err(invalid("turn.secret", too_short()));
    }
    let ttl_s = raw.ttl_s.unwrap_or(DEFAULT_TURN_TTL_S);
    if !(300..=86_400).contains(&ttl_s) {
        return Err(invalid("turn.ttl_s", "must be 300..86400 seconds"));
    }
    Ok(Turn {
        host,
        secret: Secret::new(secret),
        ttl_s,
    })
}

fn parse_ntfy(raw: RawNtfy) -> Result<Ntfy, ConfigError> {
    let url = raw
        .url
        .ok_or_else(|| invalid("ntfy.url", "is required when ntfy is set"))?;
    let parsed = Url::parse(&url).map_err(|_| invalid("ntfy.url", "is not a valid URL"))?;
    if parsed.scheme() != "https" && parsed.scheme() != "http" {
        return Err(invalid("ntfy.url", "must be an http or https URL"));
    }
    let topic = raw
        .topic
        .ok_or_else(|| invalid("ntfy.topic", "is required when ntfy is set"))?;
    if topic.trim().is_empty() {
        return Err(invalid("ntfy.topic", "must not be empty"));
    }
    let token = match raw.token {
        None => None,
        Some(value) if value.is_empty() => return Err(invalid("ntfy.token", "is empty")),
        Some(value) => Some(Secret::new(value)),
    };
    Ok(Ntfy { url, topic, token })
}

#[cfg(test)]
mod tests;
