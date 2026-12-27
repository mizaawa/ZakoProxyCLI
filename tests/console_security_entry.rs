use axum::{
    body::{Body, to_bytes},
    http::{Request, StatusCode},
};
use serde_json::{Value, json};
use tower::ServiceExt;
use zakoai_proxy::{Shared, app, new_app};

fn fixture() -> (tempfile::TempDir, Shared) {
    let dir = tempfile::tempdir().unwrap();
    let state = new_app(dir.path(), dir.path().join("web")).unwrap();
    (dir, state)
}

async fn request(
    state: &Shared,
    method: &str,
    path: &str,
    body: Option<Value>,
    cookie: &str,
    console_path: &str,
) -> (StatusCode, Vec<u8>, String) {
    let mut builder = Request::builder()
        .method(method)
        .uri(path)
        .header("x-console-path", console_path);
    if !cookie.is_empty() {
        builder = builder.header("cookie", cookie);
    }
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    let body = body.map_or_else(Body::empty, |value| Body::from(value.to_string()));
    let response = app(state.clone())
        .oneshot(builder.body(body).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let cookie = response
        .headers()
        .get("set-cookie")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .to_owned();
    let body = to_bytes(response.into_body(), 2 * 1024 * 1024)
        .await
        .unwrap()
        .to_vec();
    (status, body, cookie)
}

async fn setup(state: &Shared, password: &str) -> String {
    let (status, _, cookie) = request(
        state,
        "POST",
        "/api/setup",
        Some(json!({"username":"admin","password":password})),
        "",
        "/",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert!(!cookie.is_empty());
    cookie
}

fn settings(security_path: &str) -> Value {
    json!({
        "security_path":security_path,
        "max_retries":2,
        "failure_threshold":2,
        "cooldown_seconds":60,
        "request_timeout_seconds":120,
        "retention_days":90
    })
}

#[tokio::test]
async fn administrator_passwords_have_no_length_limit_but_cannot_be_empty() {
    let (_dir, state) = fixture();
    let initial_password = "x";
    let cookie = setup(&state, initial_password).await;
    let long_password = "密".repeat(513);
    let (status, _, _) = request(
        &state,
        "POST",
        "/api/password",
        Some(json!({
            "current_password":initial_password,
            "new_password":long_password,
            "confirm_password":long_password
        })),
        &cookie,
        "/",
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, login_cookie) = request(
        &state,
        "POST",
        "/api/login",
        Some(json!({"username":"admin","password":long_password})),
        "",
        "/",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, body, _) = request(
        &state,
        "POST",
        "/api/password",
        Some(json!({"current_password":long_password,"new_password":"","confirm_password":""})),
        &login_cookie,
        "/",
    )
    .await;
    assert_eq!(
        status,
        StatusCode::BAD_REQUEST,
        "{}",
        String::from_utf8_lossy(&body)
    );
}

#[tokio::test]
async fn recreated_administrator_accepts_long_setup_and_one_character_change() {
    let (dir, state) = fixture();
    let long = "a".repeat(4096);
    let cookie = setup(&state, &long).await;
    let (status, _, _) = request(
        &state,
        "POST",
        "/api/password",
        Some(json!({"current_password":long,"new_password":"z","confirm_password":"z"})),
        &cookie,
        "/",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = request(&state, "GET", "/api/settings", None, &cookie, "/").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    drop(state);
    let reopened = new_app(dir.path(), dir.path().join("web")).unwrap();
    let (status, _, _) = request(
        &reopened,
        "POST",
        "/api/login",
        Some(json!({"username":"admin","password":"z"})),
        "",
        "/",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    // Simulate the existing offline recovery path without touching operator data.
    reopened
        .store
        .update(|config| {
            config.username.clear();
            config.password_hash.clear();
            Ok(())
        })
        .unwrap();
    let cookie = setup(&reopened, "q").await;
    let (status, _, _) = request(&reopened, "GET", "/api/settings", None, &cookie, "/").await;
    assert_eq!(status, StatusCode::OK);
}

#[tokio::test]
async fn security_entry_can_change_disable_and_accept_trailing_slashes() {
    let (dir, state) = fixture();
    let web = dir.path().join("web");
    std::fs::create_dir_all(&web).unwrap();
    std::fs::write(web.join("index.html"), "console-entry").unwrap();
    let cookie = setup(&state, "x").await;

    let (status, _, _) = request(
        &state,
        "PUT",
        "/api/settings",
        Some(settings("hidden-entry")),
        &cookie,
        "/",
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, _) = request(&state, "GET", "/", None, "", "/").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, body, _) =
        request(&state, "GET", "/hidden-entry/", None, "", "/hidden-entry/").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, b"console-entry");
    let (status, body, _) =
        request(&state, "GET", "/api/bootstrap", None, "", "/hidden-entry/").await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    assert_eq!(
        serde_json::from_slice::<Value>(&body).unwrap()["initialized"],
        true
    );

    let (status, _, _) = request(
        &state,
        "PUT",
        "/api/settings",
        Some(settings("renamed-entry")),
        &cookie,
        "/hidden-entry/",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = request(&state, "GET", "/hidden-entry/", None, "", "/hidden-entry/").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = request(
        &state,
        "GET",
        "/renamed-entry/",
        None,
        "",
        "/renamed-entry/",
    )
    .await;
    assert_eq!(status, StatusCode::OK);

    let (status, _, _) = request(
        &state,
        "PUT",
        "/api/settings",
        Some(settings("")),
        &cookie,
        "/renamed-entry/",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = request(&state, "GET", "/", None, "", "/").await;
    assert_eq!(status, StatusCode::OK);
}

fn sso_sign(secret: &str, user: &str, ts: i64, nonce: &str) -> String {
    use sha2::{Digest, Sha256};
    const BLOCK: usize = 64;
    let mut key_block = [0u8; BLOCK];
    if secret.len() > BLOCK {
        let digest = Sha256::digest(secret.as_bytes());
        key_block[..digest.len()].copy_from_slice(&digest);
    } else {
        key_block[..secret.len()].copy_from_slice(secret.as_bytes());
    }
    let mut inner = Sha256::new();
    let mut outer = Sha256::new();
    let mut ipad = [0x36u8; BLOCK];
    let mut opad = [0x5cu8; BLOCK];
    for (pad, key) in ipad.iter_mut().zip(key_block.iter()) {
        *pad ^= key;
    }
    for (pad, key) in opad.iter_mut().zip(key_block.iter()) {
        *pad ^= key;
    }
    inner.update(ipad);
    inner.update(format!("{user}\n{ts}\n{nonce}").as_bytes());
    let inner = inner.finalize();
    outer.update(opad);
    outer.update(inner);
    hex::encode(outer.finalize())
}

async fn sso_request(
    state: &Shared,
    method: &str,
    path: &str,
    headers: &[(&str, &str)],
) -> (StatusCode, String, String) {
    let mut builder = Request::builder().method(method).uri(path);
    for (name, value) in headers {
        builder = builder.header(*name, *value);
    }
    let response = app(state.clone())
        .oneshot(builder.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let cookie = response
        .headers()
        .get("set-cookie")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .to_owned();
    let location = response
        .headers()
        .get("location")
        .and_then(|value| value.to_str().ok())
        .unwrap_or("")
        .to_owned();
    (status, cookie, location)
}

const SSO_SECRET: &str = "sso-test-secret-0123456789abcdefghijklmnopqrstuvwxyz";

#[tokio::test]
async fn sso_login_is_disabled_without_a_configured_secret() {
    let (_dir, state) = fixture();
    let _cookie = setup(&state, "password").await;
    let now = zakoai_proxy::store::now();
    let signature = sso_sign(SSO_SECRET, "admin", now, "nonce-0123456789abcdef");
    let path = format!(
        "/api/sso-login?user=admin&ts={now}&nonce=nonce-0123456789abcdef&signature={signature}"
    );
    let (status, _, _) = sso_request(&state, "GET", &path, &[("host", "console.example")]).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = sso_request(
        &state,
        "POST",
        "/api/sso-login",
        &[
            ("host", "console.example"),
            ("x-zako-sso-user", "admin"),
            ("x-zako-sso-ts", &now.to_string()),
            ("x-zako-sso-nonce", "nonce-0123456789abcdef"),
            ("x-zako-sso-signature", &signature),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn sso_login_mints_a_console_session_and_rejects_replay_and_tampering() {
    let (_dir, state) = fixture();
    let _cookie = setup(&state, "password").await;
    *state.sso.lock().unwrap() = zakoai_proxy::sso::Sso::with_secret(SSO_SECRET);
    let now = zakoai_proxy::store::now();
    let nonce = "nonce-0123456789abcdef";
    let signature = sso_sign(SSO_SECRET, "admin", now, nonce);
    let path = format!("/api/sso-login?user=admin&ts={now}&nonce={nonce}&signature={signature}");

    // Wrong authority, wrong user, wrong signature and stale timestamps are all refused.
    let (status, _, _) = sso_request(
        &state,
        "GET",
        &path,
        &[
            ("host", "bad host/value"),
            ("origin", "https://evil.example"),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    let wrong_user =
        format!("/api/sso-login?user=root&ts={now}&nonce={nonce}&signature={signature}");
    let (status, _, _) =
        sso_request(&state, "GET", &wrong_user, &[("host", "console.example")]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let bad_sig = format!(
        "/api/sso-login?user=admin&ts={now}&nonce={nonce}&signature={}",
        sso_sign(SSO_SECRET, "admin", now, "nonce-fedcba9876543210")
    );
    let (status, _, _) = sso_request(&state, "GET", &bad_sig, &[("host", "console.example")]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
    let old = now - 301;
    let stale_sig = sso_sign(SSO_SECRET, "admin", old, "nonce-stale000000000000");
    let stale = format!(
        "/api/sso-login?user=admin&ts={old}&nonce=nonce-stale000000000000&signature={stale_sig}"
    );
    let (status, _, _) = sso_request(&state, "GET", &stale, &[("host", "console.example")]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // A valid signature redirects to the console entry behind a fresh cookie.
    let (status, cookie, location) =
        sso_request(&state, "GET", &path, &[("host", "console.example")]).await;
    assert_eq!(status, StatusCode::FOUND);
    assert_eq!(location, "/");
    assert!(cookie.starts_with("zako_session="), "{cookie}");
    let (status, body, _) = request(&state, "GET", "/api/bootstrap", None, &cookie, "/").await;
    assert_eq!(status, StatusCode::OK);
    let bootstrap: Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(bootstrap["authenticated"], true);
    assert_eq!(bootstrap["username"], "admin");

    // The same signed URL cannot be replayed.
    let (status, _, _) = sso_request(&state, "GET", &path, &[("host", "console.example")]).await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);

    // The header form returns JSON plus the same cookie for server-to-server gates.
    let nonce2 = "nonce-header00000000000";
    let signature2 = sso_sign(SSO_SECRET, "admin", now, nonce2);
    let ts = now.to_string();
    let (status, cookie, _) = sso_request(
        &state,
        "POST",
        "/api/sso-login",
        &[
            ("host", "console.example"),
            ("x-zako-sso-user", "admin"),
            ("x-zako-sso-ts", &ts),
            ("x-zako-sso-nonce", nonce2),
            ("x-zako-sso-signature", &signature2),
        ],
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (status, _, _) = request(&state, "GET", "/api/settings", None, &cookie, "/").await;
    assert_eq!(status, StatusCode::OK);

    // Missing headers fail closed.
    let (status, _, _) = sso_request(
        &state,
        "POST",
        "/api/sso-login",
        &[("host", "console.example")],
    )
    .await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}
