//! Real-socket e2e: an approval is bound to the browser that asked for it (its wait cookie and
//! network prefix), and navigations must carry fetch metadata.

mod common;

use common::*;

/// An approval that lands after the hold ended is claimed by the same browser cookie and prefix,
/// once: the reload gets the 302 with the cookie, and the one after it is dropped again.
#[tokio::test]
async fn e2e_approval_after_the_hold_is_claimed_once_by_the_next_navigation() {
    let env = Env::new().await;
    let server = Server::start_with_hold(&env, None, 300).await;
    bootstrap_navigation(&server, "/").await;
    let (received, _) = raw_navigation(server.addr, "/", waiting_cookie(&server)).await;
    assert!(received.is_empty());
    let ntfy = env.wait_for_ntfy().await;
    decide(&server, &ntfy_bearer(&ntfy, 0), "approve").await;

    // Another browser in the same client prefix cannot steal this approval.
    for cookie in [
        None,
        Some("__Host-bp_wait=AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"),
    ] {
        let mut thief = http()
            .get(format!("{}/", base(server.addr)))
            .header("Sec-Fetch-Mode", "navigate")
            .header("Sec-Fetch-Dest", "document");
        if let Some(cookie) = cookie {
            thief = thief.header("Cookie", cookie);
        }
        assert!(
            tokio::time::timeout(WAIT, thief.send())
                .await
                .unwrap()
                .is_err()
        );
    }
    assert_eq!(env.ntfy.lock().unwrap().len(), 1);
    let reload = navigate(&server, "/").send().await.unwrap();
    assert_eq!(reload.status(), 302);
    assert!(
        gate_cookie_of(&reload).is_some(),
        "the reload claims the cookie"
    );

    let (again, _) = raw_navigation(server.addr, "/", waiting_cookie(&server)).await;
    assert!(again.is_empty(), "the approval is claimed only once");
}

#[tokio::test]
async fn e2e_missing_navigation_fetch_metadata_is_403_without_ntfy() {
    let env = Env::new().await;
    let server = Server::start(&env, None).await;
    for (mode, dest) in [
        (None, None),
        (Some("navigate"), None),
        (None, Some("document")),
    ] {
        let mut request = http().get(format!("{}/", base(server.addr)));
        if let Some(mode) = mode {
            request = request.header("Sec-Fetch-Mode", mode);
        }
        if let Some(dest) = dest {
            request = request.header("Sec-Fetch-Dest", dest);
        }
        let response = request.send().await.unwrap();
        assert_eq!(response.status(), 403);
        assert!(response.headers().get("set-cookie").is_none());
    }
    tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    assert!(env.ntfy.lock().unwrap().is_empty());
}
