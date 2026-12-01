//! The shared auth-failure budget and the trusted-proxy health check, through the router.

use super::*;

#[tokio::test]
async fn healthz_trusted_loopback_proxy_requires_bearer() {
    let site = site();
    let app = app_with_proxies(&site.assets, vec!["127.0.0.0/8".parse().unwrap()]);
    let req = request("GET", "/healthz", "127.0.0.1:5000");
    assert_eq!(send(app.clone(), req).await.status(), StatusCode::NOT_FOUND);
    let req = with_header(
        request("GET", "/healthz", "127.0.0.1:5000"),
        "authorization",
        &format!("Bearer {ADMIN}"),
    );
    assert_eq!(send(app, req).await.status(), StatusCode::OK);
}

#[tokio::test]
async fn admin_and_healthz_share_five_failure_prefix_lockout() {
    let site = site();
    let app = app(&site.assets);
    for i in 0..5 {
        let path = if i % 2 == 0 {
            "/__gate/manage/pcs"
        } else {
            "/healthz"
        };
        let req = with_header(
            request("GET", path, "203.0.113.9:5000"),
            "authorization",
            "Bearer wrong",
        );
        assert_eq!(send(app.clone(), req).await.status(), StatusCode::NOT_FOUND);
    }
    for path in ["/healthz", "/__gate/manage/pcs"] {
        let req = with_header(
            request("GET", path, "203.0.113.250:5000"),
            "authorization",
            &format!("Bearer {ADMIN}"),
        );
        assert_eq!(send(app.clone(), req).await.status(), StatusCode::NOT_FOUND);
        let req = with_header(
            request("GET", path, "198.51.100.9:5000"),
            "authorization",
            &format!("Bearer {ADMIN}"),
        );
        assert_eq!(send(app.clone(), req).await.status(), StatusCode::OK);
    }
}

#[tokio::test]
async fn presence_foreign_origin_and_other_methods_keep_gate_answers() {
    let site = site();
    let router = app(&site.assets);
    let uri = format!("/presence?ids={}", presence_id(1));
    let req = with_header(
        cookieless("GET", &uri, "203.0.113.9:5000"),
        "origin",
        "https://evil.example",
    );
    assert_eq!(
        send(router.clone(), req).await.status(),
        StatusCode::NOT_FOUND
    );
    let req = with_header(
        cookieless("GET", &uri, "203.0.113.9:5000"),
        "origin",
        "https://relay.test",
    );
    assert_eq!(send(router.clone(), req).await.status(), StatusCode::OK);
    let response = send(router.clone(), cookieless("POST", &uri, "203.0.113.9:5000")).await;
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
}
