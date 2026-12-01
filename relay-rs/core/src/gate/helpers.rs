//! Free helpers of the gate: cookies, response builders, hashing and random tokens.

use base64::Engine as _;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};

use super::*;

pub(super) fn ntfy_publish(
    ntfy: &NtfyConfig,
    origin: &str,
    prefix: Prefix,
    approve: &str,
    deny: &str,
) -> GateEffect {
    let decision_url = format!("{origin}/__gate/decision");
    let body = serde_json::json!({
        "topic": ntfy.topic.as_str(),
        "title": "BubblePlay access request",
        "message": format!("Browser navigation awaiting approval from client prefix {prefix}"),
        "tags": ["lock"],
        "actions": [
            {
                "action": "http",
                "label": "Approve",
                "url": decision_url.as_str(),
                "method": "POST",
                "headers": { "Authorization": format!("Bearer {approve}") },
                "body": "approve",
                "clear": true
            },
            {
                "action": "http",
                "label": "Deny",
                "url": decision_url.as_str(),
                "method": "POST",
                "headers": { "Authorization": format!("Bearer {deny}") },
                "body": "deny",
                "clear": true
            }
        ]
    });
    let mut headers = vec![("Content-Type".to_string(), "application/json".to_string())];
    if let Some(token) = &ntfy.token {
        headers.push(("Authorization".to_string(), format!("Bearer {token}")));
    }
    GateEffect::NtfyPublish {
        url: ntfy.url.clone(),
        headers,
        body: serde_json::to_vec(&body).unwrap_or_default(),
    }
}

pub(super) fn cookie_hashes(cookie: Option<&str>) -> impl Iterator<Item = [u8; 32]> + '_ {
    cookie
        .unwrap_or("")
        .split(';')
        .filter_map(|part| part.trim().strip_prefix(COOKIE_PREFIX))
        .map(sha256)
}

pub(super) fn wait_cookie_hash(cookie: Option<&str>) -> Option<[u8; 32]> {
    let mut values = cookie
        .unwrap_or("")
        .split(';')
        .filter_map(|part| part.trim().strip_prefix(WAIT_COOKIE_PREFIX));
    let value = values.next()?;
    // Reject ambiguous duplicate cookies and require the canonical 256-bit token.
    if values.next().is_some() || URL_SAFE_NO_PAD.decode(value).ok()?.len() != 32 {
        return None;
    }
    Some(sha256(value))
}

pub(super) fn hashes_equal(left: &[u8; 32], right: &[u8; 32]) -> bool {
    // CtOutput's equality uses the digest crate's constant-time comparison.
    hmac::digest::CtOutput::<Sha256>::new((*left).into())
        == hmac::digest::CtOutput::<Sha256>::new((*right).into())
}

pub(super) fn set_cookie(value: &str) -> String {
    format!(
        "{COOKIE_NAME}={value}; Max-Age={COOKIE_MAX_AGE_SECS}; Path=/; Secure; HttpOnly; SameSite=Lax"
    )
}

pub(super) fn no_content() -> Response {
    Response {
        status: 204,
        headers: common_headers(),
        body: Vec::new(),
    }
}

/// A plain 403 for a gated request that cannot open an approval.
pub(super) fn forbidden() -> Response {
    plain(403, "Forbidden")
}

/// A plain 429 for a gate endpoint that is over its capacity.
pub(super) fn too_many_requests() -> Response {
    plain(429, "Too many requests.")
}

pub(super) fn plain(status: u16, text: &str) -> Response {
    let mut headers = common_headers();
    headers.push(("Content-Type".into(), "text/plain; charset=utf-8".into()));
    Response {
        status,
        headers,
        body: text.as_bytes().to_vec(),
    }
}

pub(super) fn is_navigation(mode: Option<&str>, dest: Option<&str>) -> bool {
    mode == Some("navigate") && dest == Some("document")
}

/// True for `scheme://host[:port]` with a lowercase `http` or `https` scheme, a
/// lowercase host, and a port only when it is not the scheme's default. No
/// userinfo, path, query or fragment.
pub(super) fn is_canonical_origin(origin: &str) -> bool {
    if origin != origin.to_ascii_lowercase() || origin.bytes().any(|b| b.is_ascii_whitespace()) {
        return false;
    }
    let Some((scheme, authority)) = origin.split_once("://") else {
        return false;
    };
    let default_port = match scheme {
        "http" => "80",
        "https" => "443",
        _ => return false,
    };
    if authority.is_empty() || authority.contains(['/', '?', '#', '@']) {
        return false;
    }
    let port = if let Some(rest) = authority.strip_prefix('[') {
        // An IPv6 literal in brackets, then an optional port.
        let Some(end) = rest.find(']') else {
            return false;
        };
        let literal = &rest[..end];
        let literal_ok = !literal.is_empty()
            && literal
                .bytes()
                .all(|b| b.is_ascii_hexdigit() || b == b':' || b == b'.');
        if !literal_ok {
            return false;
        }
        match &rest[end + 1..] {
            "" => None,
            after => match after.strip_prefix(':') {
                Some(port) => Some(port),
                None => return false,
            },
        }
    } else {
        let (host, port) = match authority.split_once(':') {
            Some((host, port)) => (host, Some(port)),
            None => (authority, None),
        };
        let host_ok = !host.is_empty()
            && host
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'.');
        if !host_ok {
            return false;
        }
        port
    };
    match port {
        None => true,
        Some(port) => {
            // Digits only, no leading zero (so no "0" either), and not the
            // scheme's default port, which the canonical form omits.
            !port.is_empty()
                && port.bytes().all(|b| b.is_ascii_digit())
                && !port.starts_with('0')
                && port != default_port
                && port.parse::<u16>().is_ok()
        }
    }
}

pub(super) fn common_headers() -> Vec<(String, String)> {
    vec![
        ("Cache-Control".into(), "no-store".into()),
        ("X-Content-Type-Options".into(), "nosniff".into()),
        ("X-Frame-Options".into(), "DENY".into()),
        ("Referrer-Policy".into(), "no-referrer".into()),
    ]
}

pub(super) fn sha256(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

pub(super) fn random_string(rng: &mut dyn RelayRng, len: usize) -> String {
    let mut buf = vec![0u8; len];
    rng.fill(&mut buf);
    URL_SAFE_NO_PAD.encode(buf)
}

/// 32 random bytes, base64url without padding.
pub(super) fn random_token(rng: &mut dyn RelayRng) -> String {
    random_string(rng, 32)
}

/// Counts one event for `prefix` in a per-prefix table of `(window start, count)`. A full table
/// evicts the entry with the oldest window first, so a fresh prefix is always tracked and never
/// refused for lack of room.
pub(crate) fn count_failure(table: &mut BTreeMap<Prefix, (u64, u32)>, prefix: Prefix, now_ms: u64) {
    if !table.contains_key(&prefix) && table.len() >= MAX_TRACKED_PREFIXES {
        let oldest = table
            .iter()
            .min_by_key(|(_, (start, _))| *start)
            .map(|(prefix, _)| *prefix);
        if let Some(oldest) = oldest {
            table.remove(&oldest);
        }
    }
    let entry = table.entry(prefix).or_insert((now_ms, 0));
    entry.1 = entry.1.saturating_add(1);
}

impl Gate {
    /// Whether a new approval fits: under the waiting cap, the prefix not cooling down, and room
    /// in the cooldown map and the pending list. `sweep` pruned expired entries.
    pub(super) fn has_room(&self, prefix: Prefix, now_ms: u64) -> bool {
        let waiting = self
            .pending
            .iter()
            .filter(|pending| pending.state == State::Waiting)
            .count();
        let cooling = self
            .cooldowns
            .get(&prefix)
            .is_some_and(|until| *until > now_ms);
        let cooldowns_full =
            !self.cooldowns.contains_key(&prefix) && self.cooldowns.len() >= MAX_TRACKED_PREFIXES;
        let pending_full = self.pending.len() >= MAX_TRACKED_PREFIXES;
        waiting < MAX_PENDING && !cooling && !cooldowns_full && !pending_full
    }

    /// The 302 back to the same URL that sets the waiting cookie.
    pub(super) fn wait_redirect(&self, location: String, wait: &str) -> Response {
        let mut headers = common_headers();
        headers.push(("Location".into(), location));
        headers.push((
            "Set-Cookie".into(),
            format!(
                "{WAIT_COOKIE_NAME}={wait}; Max-Age={}; Path=/; Secure; HttpOnly; SameSite=Lax",
                self.config.approval_ttl_secs.saturating_mul(2)
            ),
        ));
        Response {
            status: 302,
            headers,
            body: Vec::new(),
        }
    }

    /// Takes one approval prompt from the relay-wide and the per-prefix budgets. `false` when
    /// either is spent; nothing is counted then.
    pub(super) fn take_ntfy_budget(&mut self, prefix: Prefix, now_ms: u64) -> bool {
        let global_spent = self
            .ntfy_rate
            .is_some_and(|(_, count)| count >= self.config.ntfy_rate.limit);
        let prefix_spent = self
            .ntfy_prefixes
            .get(&prefix)
            .is_some_and(|(_, count)| *count >= self.config.ntfy_prefix_limit);
        if global_spent || prefix_spent {
            return false;
        }
        count_failure(&mut self.ntfy_prefixes, prefix, now_ms);
        let entry = self.ntfy_rate.get_or_insert((now_ms, 0));
        entry.1 = entry.1.saturating_add(1);
        true
    }
}

/// Drops entries whose window has ended.
pub(super) fn expire(table: &mut BTreeMap<Prefix, (u64, u32)>, now_ms: u64, rate: RateLimit) {
    table.retain(|_, (start, _)| now_ms.saturating_sub(*start) < rate.window_ms);
}

/// Rejects zero limits and windows in the gate's budgets.
pub(super) fn validate_rates(config: &GateConfig) -> Result<(), ConfigError> {
    let rates = [
        ("ntfy_rate", config.ntfy_rate),
        ("auth_failure_rate", config.auth_failure_rate),
    ];
    for (name, rate) in rates {
        if rate.limit == 0 || rate.window_ms == 0 {
            return Err(ConfigError::InvalidRateLimit(name));
        }
    }
    if config.ntfy_prefix_limit == 0 {
        return Err(ConfigError::InvalidRateLimit("ntfy_prefix_limit"));
    }
    Ok(())
}
