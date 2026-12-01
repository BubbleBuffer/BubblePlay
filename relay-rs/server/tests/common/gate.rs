//! Gate helpers for the e2e tests: the browser navigation, wait cookie and approval flow.

use super::*;

/// A top-level navigation to `path`, retaining this browser's waiting cookie.
pub fn navigate(server: &Server, path: &str) -> reqwest::RequestBuilder {
    let request = http()
        .get(format!("{}{path}", base(server.addr)))
        .header("Accept", "text/html")
        .header("Sec-Fetch-Dest", "document")
        .header("Sec-Fetch-Mode", "navigate");
    match server.wait_cookie.lock().unwrap().as_ref() {
        Some(cookie) => request.header("Cookie", cookie),
        None => request,
    }
}

/// The initial response sets the pending browser secret before any request
/// can enter the silent hold. Keep it for this test browser's later reloads.
pub async fn bootstrap_navigation(server: &Server, path: &str) {
    let response = navigate(server, path).send().await.unwrap();
    assert_eq!(response.status(), 302);
    let set = response
        .headers()
        .get("set-cookie")
        .unwrap()
        .to_str()
        .unwrap();
    assert!(set.starts_with("__Host-bp_wait="));
    for attribute in ["Secure", "HttpOnly", "SameSite=Strict", "Path=/"] {
        assert!(set.contains(attribute), "{attribute}");
    }
    *server.wait_cookie.lock().unwrap() = Some(set.split(';').next().unwrap().to_string());
}

pub fn waiting_cookie(server: &Server) -> Option<String> {
    server.wait_cookie.lock().unwrap().clone()
}

/// The approve (index 0) or deny (index 1) bearer of an ntfy publish.
pub fn ntfy_bearer(ntfy: &Value, index: usize) -> String {
    ntfy["actions"][index]["headers"]["Authorization"]
        .as_str()
        .unwrap()
        .strip_prefix("Bearer ")
        .unwrap()
        .to_string()
}

/// POSTs a decision with `bearer` and `action` and checks the 204.
pub async fn decide(server: &Server, bearer: &str, action: &str) {
    let decision = http()
        .post(format!("{}/__gate/decision", base(server.addr)))
        .header("Authorization", format!("Bearer {bearer}"))
        .body(action.to_string())
        .send()
        .await
        .unwrap();
    assert_eq!(decision.status(), 204);
}

/// The `__Host-gate=<value>` pair a response sets, if any.
pub fn gate_cookie_of(response: &reqwest::Response) -> Option<String> {
    response
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|value| value.to_str().ok())
        .find(|value| value.starts_with("__Host-gate="))
        .map(|value| value.split(';').next().unwrap().to_string())
}

/// Runs a browser through the bootstrap redirect and cookie-bearing hold,
/// approves it through ntfy, and returns the `__Host-gate=<value>` cookie pair.
pub async fn browser_cookie(server: &Server, env: &Env) -> String {
    bootstrap_navigation(server, "/").await;
    let held = tokio::spawn(navigate(server, "/").send());
    let ntfy = env.wait_for_ntfy().await;
    decide(server, &ntfy_bearer(&ntfy, 0), "approve").await;
    let admitted = timeout(Duration::from_secs(10), held)
        .await
        .expect("the held navigation is answered after the approval")
        .unwrap()
        .unwrap();
    assert_eq!(admitted.status(), 302);
    assert_eq!(
        admitted.headers().get("location").unwrap(),
        &format!("{ORIGIN}/")
    );
    gate_cookie_of(&admitted).expect("the admitted navigation sets the gate cookie")
}

/// Sends a raw HTTP/1.1 navigation with the supplied waiting cookie and reads until the server closes the
/// connection. Returns every byte the server wrote, and how long it took.
pub async fn raw_navigation(
    addr: SocketAddr,
    path: &str,
    cookie: Option<String>,
) -> (Vec<u8>, Duration) {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let started = std::time::Instant::now();
    let mut stream = TcpStream::connect(addr).await.unwrap();
    let cookie = cookie
        .map(|value| format!("Cookie: {value}\r\n"))
        .unwrap_or_default();
    let request = format!(
        "GET {path} HTTP/1.1\r\nHost: {addr}\r\nAccept: text/html\r\n\
         Sec-Fetch-Dest: document\r\nSec-Fetch-Mode: navigate\r\n{cookie}\r\n"
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut received = Vec::new();
    // A reset counts as a close: what was read before it is kept.
    let _ = timeout(Duration::from_secs(40), stream.read_to_end(&mut received))
        .await
        .expect("the server ends the connection");
    (received, started.elapsed())
}
