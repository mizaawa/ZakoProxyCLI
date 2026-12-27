use axum::{
    Json, Router,
    body::{Body, to_bytes},
    extract::State,
    http::{HeaderMap, Request, StatusCode},
    response::{IntoResponse, Response},
};
use serde_json::{Value, json};
use std::net::SocketAddr;
use std::os::unix::fs::PermissionsExt;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicBool, AtomicUsize, Ordering},
};
use tokio_rustls::{
    TlsAcceptor,
    rustls::{
        self,
        pki_types::{CertificateDer, PrivatePkcs8KeyDer},
    },
};
use tower::ServiceExt;
use zakoai_proxy::{Shared, app, new_app};

struct Server(tokio::task::JoinHandle<()>);

const OFFICIAL_UPSTREAM_KEY: &str = "sk-official-import-secret-9201";
const OFFICIAL_URL: &str = "https://zakoapi.ai";
const OFFICIAL_CERTIFICATE: &[u8] = include_bytes!("fixtures/official-provider/cert.der");

#[tokio::test]
async fn official_provider_is_pinned_editable_and_requires_login_for_keys() {
    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let official_id = "official-zayuai";
    let (status, initial, _) = request(&state, "GET", "/api/providers", Value::Null, &cookie).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(initial[0]["id"], official_id);
    assert_eq!(initial[0]["name"], "杂鱼AI");
    assert_eq!(initial[0]["base_url"], "https://zakoapi.ai");
    assert_eq!(initial[0]["kind"], "sub2api");
    assert_eq!(initial[0]["auth_mode"], "password");
    for flag in ["official", "is_official", "pinned"] {
        assert_eq!(initial[0][flag], true);
    }
    assert_eq!(initial[0]["readonly"], false);
    assert_eq!(initial[0]["status"], "not_authenticated");
    for field in [
        "balance",
        "today_usage",
        "total_usage",
        "total_recharged",
        "last_synced_at",
    ] {
        assert!(initial[0][field].is_null());
    }
    for flag in ["has_password", "has_access_token", "has_refresh_token"] {
        assert_eq!(initial[0][flag], false);
    }
    let (url, mock, _server) = mock_server().await;
    let mut input = form(&url, "sub2api", "token");
    input["access_token"] = json!("direct-access-secret");
    let (status, saved, _) =
        request(&state, "POST", "/api/providers", input.clone(), &cookie).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(saved["official"], false);
    let (_, listed, _) = request(&state, "GET", "/api/providers", Value::Null, &cookie).await;
    assert_eq!(listed[0], initial[0]);
    assert_eq!(listed[1]["id"], saved["id"]);
    let (status, rejected, _) = request(
        &state,
        "DELETE",
        &format!("/api/providers/{official_id}"),
        Value::Null,
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{rejected}");
    for (method, suffix, body) in [
        ("GET", "keys", Value::Null),
        ("GET", "groups", Value::Null),
        ("POST", "keys", json!({"group_id":"7"})),
    ] {
        let (status, body, _) = request(
            &state,
            method,
            &format!("/api/providers/{official_id}/{suffix}"),
            body,
            &cookie,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{body}");
        assert!(body["error"].as_str().unwrap().contains("登录"));
    }
    for path in ["/api/accounts", "/api/models/discover"] {
        let (status, body, _) = request(&state, "POST", path, json!({
            "name":"Blocked official import","provider_id":official_id,"provider_key_id":"1",
            "endpoint":"","api_key":"","models":["mock"],"group_ids":[],"protocols":["responses"],"enabled":true
        }), &cookie).await;
        assert_eq!(status, StatusCode::CONFLICT, "{path}: {body}");
        assert!(body["error"].as_str().unwrap().contains("登录"));
    }
    assert!(mock.calls.lock().unwrap().is_empty());
    assert_eq!(state.store.config().unwrap().providers.len(), 1);
}

#[tokio::test]
async fn official_provider_password_login_persists_refreshes_and_imports_keys() {
    let (dir, mut state) = fixture();
    let (address, mock, _server) = official_mock_server().await;
    use_official_mock(&mut state, address);
    let cookie = setup(&state).await;
    let official_id = "official-zayuai";
    let mut input = form(OFFICIAL_URL, "sub2api", "password");
    input["name"] = json!("杂鱼AI");
    input["username"] = json!("sub@example.com");
    input["password"] = json!("sub-password-secret");
    input["id"] = json!(official_id);
    let (status, tested, _) = request(
        &state,
        "POST",
        "/api/providers/test",
        input.clone(),
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{tested}");
    assert_eq!(tested["ok"], true);
    assert_metrics(&tested, 12.5, 1.25, 7.5, 20.0);
    assert_private(&tested);
    assert!(state.store.config().unwrap().providers.is_empty());

    let (status, saved, _) = request(
        &state,
        "PUT",
        &format!("/api/providers/{official_id}"),
        input.clone(),
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["id"], official_id);
    assert_eq!(saved["base_url"], OFFICIAL_URL);
    assert_eq!(saved["has_password"], true);
    assert_eq!(saved["readonly"], false);
    for flag in ["official", "is_official", "pinned"] {
        assert_eq!(saved[flag], true);
    }
    assert_private(&saved);
    assert_eq!(state.store.config().unwrap().providers.len(), 1);
    assert_private(&serde_json::to_value(state.store.config().unwrap()).unwrap());

    let (status, refreshed, _) = request(
        &state,
        "POST",
        &format!("/api/providers/{official_id}/refresh"),
        Value::Null,
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{refreshed}");
    assert_eq!(refreshed["status"], "connected");
    assert_metrics(&refreshed, 12.5, 1.25, 7.5, 20.0);
    assert_private(&refreshed);
    let (status, listed, _) = request(&state, "GET", "/api/providers", Value::Null, &cookie).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0], refreshed);

    let (status, keys, _) = request(
        &state,
        "GET",
        &format!("/api/providers/{official_id}/keys"),
        Value::Null,
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{keys}");
    assert_eq!(keys["keys"][0]["id"], "1");
    assert_eq!(keys["keys"][0]["available"], true);
    assert_eq!(keys["keys"][0]["group_name"], "vip");
    assert_private(&keys);
    let (status, groups, _) = request(
        &state,
        "GET",
        &format!("/api/providers/{official_id}/groups"),
        Value::Null,
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{groups}");
    assert_eq!(groups["groups"][0]["id"], "7");

    let (status, imported, _) = request(
        &state,
        "POST",
        "/api/accounts",
        json!({"name":"Official imported account","provider_id":official_id,"provider_key_id":"1",
            "endpoint":"","api_key":"","models":["official-model"],"group_ids":[],"protocols":["responses"],"enabled":true}),
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{imported}");
    assert_eq!(imported["provider_binding"]["provider_id"], official_id);
    assert_eq!(imported["provider_binding"]["status"], "active");
    assert_eq!(imported["endpoint"], OFFICIAL_URL);
    assert_private(&imported);
    let account = state
        .store
        .config()
        .unwrap()
        .accounts
        .into_iter()
        .next()
        .unwrap();
    assert_eq!(
        state.store.unseal(&account.api_key).unwrap(),
        OFFICIAL_UPSTREAM_KEY
    );
    assert_private(&serde_json::to_value(state.store.config().unwrap()).unwrap());
    drop(state);

    let mut reopened = new_app(dir.path(), dir.path().join("web")).unwrap();
    use_official_mock(&mut reopened, address);
    let (status, _, cookie) = request(
        &reopened,
        "POST",
        "/api/login",
        json!({"username":"admin","password":"integration-password-123"}),
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, listed, _) = request(&reopened, "GET", "/api/providers", Value::Null, &cookie).await;
    assert_eq!(listed.as_array().unwrap().len(), 1);
    assert_eq!(listed[0]["id"], official_id);
    assert_eq!(listed[0]["has_password"], true);
    assert_eq!(listed[0]["status"], "connected");
    assert_eq!(listed[0]["base_url"], OFFICIAL_URL);
    assert_private(&listed);

    input["password"] = json!("");
    input["notes"] = json!("Edited after restart");
    let (status, edited, _) = request(
        &reopened,
        "PUT",
        &format!("/api/providers/{official_id}"),
        input,
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(edited["notes"], "Edited after restart");
    assert_eq!(edited["has_password"], true);
    let (status, refreshed, _) = request(
        &reopened,
        "POST",
        &format!("/api/providers/{official_id}/refresh"),
        Value::Null,
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{refreshed}");
    assert_eq!(refreshed["status"], "connected");
    let (status, binding, _) = request(
        &reopened,
        "GET",
        &format!("/api/accounts/{}/provider-binding", account.id),
        Value::Null,
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{binding}");
    assert_eq!(binding["available"], true);
    assert_private(&binding);
    let (status, rejected, _) = request(
        &reopened,
        "DELETE",
        &format!("/api/providers/{official_id}"),
        Value::Null,
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::FORBIDDEN, "{rejected}");
    assert_eq!(reopened.store.config().unwrap().providers.len(), 1);
    assert!(
        mock.calls
            .lock()
            .unwrap()
            .iter()
            .any(|call| call.path == "/api/v1/auth/login")
    );
}

#[tokio::test]
async fn official_name_and_url_cannot_be_changed_by_save_or_login_test() {
    let (_dir, mut state) = fixture();
    let (address, mock, _server) = official_mock_server().await;
    use_official_mock(&mut state, address);
    let cookie = setup(&state).await;
    let mut input = form(OFFICIAL_URL, "sub2api", "password");
    input["id"] = json!("official-zayuai");
    input["name"] = json!("杂鱼AI");
    input["username"] = json!("sub@example.com");
    input["password"] = json!("sub-password-secret");
    // Verify the same invariant before the first save and after configuration exists.
    for saved in [false, true] {
        if saved {
            let (status, result, _) = request(
                &state,
                "PUT",
                "/api/providers/official-zayuai",
                input.clone(),
                &cookie,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{result}");
        }
        let before = serde_json::to_value(state.store.config().unwrap()).unwrap();
        let (_, initial_list, _) =
            request(&state, "GET", "/api/providers", Value::Null, &cookie).await;
        mock.calls.lock().unwrap().clear();
        for (field, value) in [
            ("name", "Renamed official provider"),
            ("kind", "newapi"),
            ("base_url", "https://st.zakoapi.ai"),
            ("base_url", "https://zakoapi.ai.evil.invalid"),
            ("base_url", "http://zakoapi.ai"),
            ("base_url", "https://zakoapi.ai:444"),
            ("base_url", "https://zakoapi.ai/alternate"),
        ] {
            let mut changed = input.clone();
            changed[field] = json!(value);
            for (method, path) in [
                ("PUT", "/api/providers/official-zayuai"),
                ("POST", "/api/providers/test"),
            ] {
                let (status, result, _) =
                    request(&state, method, path, changed.clone(), &cookie).await;
                assert_eq!(
                    status,
                    StatusCode::BAD_REQUEST,
                    "{method} {field}={value}: {result}"
                );
                assert!(
                    result["error"].as_str().unwrap().contains("不可修改"),
                    "{result}"
                );
                assert_eq!(
                    serde_json::to_value(state.store.config().unwrap()).unwrap(),
                    before
                );
                let (_, listed, _) =
                    request(&state, "GET", "/api/providers", Value::Null, &cookie).await;
                assert_eq!(listed, initial_list);
                assert!(
                    mock.calls.lock().unwrap().is_empty(),
                    "rejected {field} contacted upstream"
                );
            }
        }
    }
}

#[tokio::test]
async fn ordinary_provider_name_and_url_remain_editable() {
    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let (url, _mock, _server) = mock_server().await;
    let (other_url, other_mock, _other_server) = mock_server().await;
    let mut input = form(&url, "sub2api", "password");
    input["username"] = json!("sub@example.com");
    input["password"] = json!("sub-password-secret");
    let original = create_and_refresh(&state, input.clone(), &cookie).await;
    let id = original["id"].as_str().unwrap();
    input["id"] = json!(id);
    input["name"] = json!("Edited ordinary provider");
    input["base_url"] = json!(other_url);
    let (status, tested, _) = request(
        &state,
        "POST",
        "/api/providers/test",
        input.clone(),
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{tested}");
    assert_eq!(tested["ok"], true);
    let (status, edited, _) = request(
        &state,
        "PUT",
        &format!("/api/providers/{id}"),
        input,
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(edited["name"], "Edited ordinary provider");
    assert_eq!(edited["base_url"], other_url);
    assert_eq!(edited["official"], false);
    assert_private(&edited);
    assert!(
        other_mock
            .calls
            .lock()
            .unwrap()
            .iter()
            .any(|call| call.path == "/api/v1/auth/login")
    );
}

struct TlsListener {
    tcp: tokio::net::TcpListener,
    acceptor: TlsAcceptor,
}

impl axum::serve::Listener for TlsListener {
    type Io = tokio_rustls::server::TlsStream<tokio::net::TcpStream>;
    type Addr = SocketAddr;

    async fn accept(&mut self) -> (Self::Io, Self::Addr) {
        loop {
            let (stream, address) = self.tcp.accept().await.unwrap();
            if let Ok(Ok(stream)) = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                self.acceptor.accept(stream),
            )
            .await
            {
                return (stream, address);
            }
        }
    }

    fn local_addr(&self) -> std::io::Result<Self::Addr> {
        self.tcp.local_addr()
    }
}

async fn official_mock_server() -> (SocketAddr, Arc<Mock>, Server) {
    let mock = Arc::new(Mock::default());
    let tcp = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = tcp.local_addr().unwrap();
    let config = rustls::ServerConfig::builder_with_provider(Arc::new(
        rustls::crypto::ring::default_provider(),
    ))
    .with_safe_default_protocol_versions()
    .unwrap()
    .with_no_client_auth()
    .with_single_cert(
        vec![CertificateDer::from(OFFICIAL_CERTIFICATE.to_vec())],
        PrivatePkcs8KeyDer::from(include_bytes!("fixtures/official-provider/key.der").to_vec())
            .into(),
    )
    .unwrap();
    let listener = TlsListener {
        tcp,
        acceptor: TlsAcceptor::from(Arc::new(config)),
    };
    let router = Router::new().fallback(upstream).with_state(mock.clone());
    let server = Server(tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    }));
    (address, mock, server)
}

fn use_official_mock(state: &mut Shared, address: SocketAddr) {
    Arc::get_mut(state).unwrap().client = reqwest::Client::builder()
        .no_proxy()
        .resolve("zakoapi.ai", address)
        .add_root_certificate(reqwest::Certificate::from_der(OFFICIAL_CERTIFICATE).unwrap())
        .build()
        .unwrap();
}
impl Drop for Server {
    fn drop(&mut self) {
        self.0.abort();
    }
}

#[derive(Clone, Debug)]
struct Call {
    path: String,
    headers: HeaderMap,
    body: Value,
}

#[derive(Default)]
struct Mock {
    calls: Mutex<Vec<Call>>,
    unavailable: AtomicBool,
    fail_stats: AtomicBool,
    extra_quota: AtomicUsize,
    require_turnstile: AtomicBool,
    omit_refresh_token: AtomicBool,
    expire_login_access: AtomicBool,
    minimum_token: AtomicUsize,
    refreshes: AtomicUsize,
}

async fn upstream(State(mock): State<Arc<Mock>>, req: Request<Body>) -> Response {
    let path = req.uri().path().to_owned();
    let headers = req.headers().clone();
    let bytes = to_bytes(req.into_body(), 1024 * 1024).await.unwrap();
    let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    mock.calls.lock().unwrap().push(Call {
        path: path.clone(),
        headers: headers.clone(),
        body: body.clone(),
    });
    if mock.unavailable.load(Ordering::SeqCst) {
        return (
            StatusCode::BAD_GATEWAY,
            Json(json!({"message":"upstream unavailable"})),
        )
            .into_response();
    }
    let header = |name: &str| {
        headers
            .get(name)
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
    };
    if path == "/api/user/login" {
        if body["username"] != "new-user" || body["password"] != "new-password-secret" {
            if body["username"] == "new-user-v2" && body["password"] == "new-password-secret" {
                return Json(json!({"success":true,"data":{"access_token":"new-login-access-secret","token_type":"Bearer","user":{"id":42}}})).into_response();
            }
            return Json(json!({"success":false,"message":"invalid login"})).into_response();
        }
        let mut response = Json(json!({"success":true,"data":{"id":42}})).into_response();
        response.headers_mut().append(
            "set-cookie",
            "session=upstream-cookie-secret; HttpOnly; Path=/"
                .parse()
                .unwrap(),
        );
        response.headers_mut().append(
            "set-cookie",
            "device=upstream-device; Path=/".parse().unwrap(),
        );
        return response;
    }
    if path.starts_with("/api/") && !path.starts_with("/api/v1/") {
        if path == "/api/status" {
            return Json(json!({"success":true,"data":{"quota_per_unit":18000}})).into_response();
        }
        let valid_cookie = header("cookie").contains("session=upstream-cookie-secret")
            && header("cookie").contains("device=upstream-device");
        let modern_auth = header("new-api-user").is_empty()
            && matches!(
                header("authorization"),
                "Bearer nap_system-token-secret" | "Bearer new-login-access-secret"
            );
        if !modern_auth
            && (header("new-api-user") != "42"
                || !(valid_cookie || header("authorization") == "Bearer system-token-secret"))
        {
            return Json(json!({"success":false,"message":"invalid session"})).into_response();
        }
        return Json(match path.as_str() {
            "/api/user/self" => json!({"success":true,"data":{"id":42,"quota":36000+mock.extra_quota.load(Ordering::SeqCst),"used_quota":18000,"group":"default"}}),
            "/api/log/self/stat" => json!({"success":true,"data":{"quota":9000}}),
            "/api/user/self/groups" | "/api/user/groups" => json!({"success":true,"data":{"default":1}}),
            "/api/pricing" => json!({"success":true,"data":[]}),
            _ => json!({"success":false,"message":"unexpected endpoint"}),
        }).into_response();
    }
    if path == "/api/v1/auth/login" {
        if body["email"] != "sub@example.com" || body["password"] != "sub-password-secret" {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({"message":"invalid login"})),
            )
                .into_response();
        }
        if mock.require_turnstile.load(Ordering::SeqCst)
            && body["turnstile_token"] != "mock-turnstile-proof-never-persist"
        {
            return (
                StatusCode::FORBIDDEN,
                Json(json!({"message":"turnstile verification required"})),
            )
                .into_response();
        }
        let access_token = if mock.require_turnstile.load(Ordering::SeqCst)
            && mock.minimum_token.load(Ordering::SeqCst) > 0
            && !mock.expire_login_access.load(Ordering::SeqCst)
        {
            format!(
                "rotated-access-secret-{}",
                mock.minimum_token.load(Ordering::SeqCst)
            )
        } else {
            "password-access-secret".into()
        };
        let mut data = json!({
            "access_token":access_token,
            "token_type":"Bearer",
            "expires_in":3600
        });
        if !mock.omit_refresh_token.load(Ordering::SeqCst) {
            data["refresh_token"] = json!("initial-refresh-secret");
        }
        return Json(json!({"code":0,"data":data})).into_response();
    }
    if path == "/api/v1/settings/public" {
        return Json(json!({
            "code": 0,
            "data": {
                "turnstile_enabled": mock.require_turnstile.load(Ordering::SeqCst),
                "turnstile_site_key": if mock.require_turnstile.load(Ordering::SeqCst) {
                    "mock-site-key-public"
                } else {
                    ""
                }
            }
        }))
        .into_response();
    }
    if path == "/api/v1/auth/refresh" {
        let count = mock.refreshes.load(Ordering::SeqCst);
        let expected = if count == 0 {
            "initial-refresh-secret".to_owned()
        } else {
            format!("rotated-refresh-secret-{count}")
        };
        if body["refresh_token"] != expected {
            return (
                StatusCode::UNAUTHORIZED,
                Json(json!({"message":"invalid refresh token"})),
            )
                .into_response();
        }
        let next = mock.refreshes.fetch_add(1, Ordering::SeqCst) + 1;
        return Json(json!({"code":0,"data":{"access_token":format!("rotated-access-secret-{next}"),"refresh_token":format!("rotated-refresh-secret-{next}"),"token_type":"Bearer","expires_in":3600}})).into_response();
    }
    let version = header("authorization")
        .strip_prefix("Bearer rotated-access-secret-")
        .and_then(|v| v.parse::<usize>().ok());
    let basic = matches!(
        header("authorization"),
        "Bearer password-access-secret" | "Bearer direct-access-secret"
    );
    if !(version.is_some_and(|v| v >= mock.minimum_token.load(Ordering::SeqCst))
        || (basic && mock.minimum_token.load(Ordering::SeqCst) == 0))
    {
        return (
            StatusCode::UNAUTHORIZED,
            Json(json!({"message":"expired access token"})),
        )
            .into_response();
    }
    if path == "/api/v1/usage/dashboard/stats" && mock.fail_stats.load(Ordering::SeqCst) {
        return (
            StatusCode::BAD_GATEWAY,
            Json(json!({"message":"stats temporarily unavailable"})),
        )
            .into_response();
    }
    Json(match path.as_str() {
        "/api/v1/auth/me" => json!({"code":0,"data":{"id":7,"balance":12.5}}),
        "/api/v1/usage/dashboard/stats" => {
            json!({"code":0,"data":{"today_actual_cost":1.25,"total_actual_cost":7.5}})
        }
        "/api/v1/keys" => json!({"code":0,"data":{"items":[{"id":1,"name":"Official key","key":OFFICIAL_UPSTREAM_KEY,"group_id":7,"group":{"id":7,"name":"vip","rate_multiplier":1.5},"status":"active","expires_at":null,"quota":0,"quota_used":0}],"total":1}}),
        "/api/v1/groups/available" => json!({"code":0,"data":[{"id":7,"name":"vip","rate_multiplier":1.5}]}),
        "/api/v1/groups/rates" => json!({"code":0,"data":{"7":1.5}}),
        _ => json!({"code":0,"data":{}}),
    })
    .into_response()
}

async fn mock_server() -> (String, Arc<Mock>, Server) {
    let mock = Arc::new(Mock::default());
    let router = Router::new().fallback(upstream).with_state(mock.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let server = Server(tokio::spawn(async move {
        axum::serve(listener, router).await.unwrap();
    }));
    (url, mock, server)
}

fn fixture() -> (tempfile::TempDir, Shared) {
    let dir = tempfile::tempdir().unwrap();
    let state = new_app(dir.path(), dir.path().join("web")).unwrap();
    (dir, state)
}

async fn request(
    s: &Shared,
    method: &str,
    path: &str,
    body: Value,
    cookie: &str,
) -> (StatusCode, Value, String) {
    let response = app(s.clone())
        .oneshot(
            Request::builder()
                .method(method)
                .uri(path)
                .header("content-type", "application/json")
                .header("cookie", cookie)
                .header("x-console-path", "/")
                .body(if body.is_null() {
                    Body::empty()
                } else {
                    Body::from(body.to_string())
                })
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let cookie = response
        .headers()
        .get("set-cookie")
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .split(';')
        .next()
        .unwrap_or("")
        .to_owned();
    let bytes = to_bytes(response.into_body(), 1024 * 1024).await.unwrap();
    (
        status,
        serde_json::from_slice(&bytes).unwrap_or(Value::Null),
        cookie,
    )
}

async fn setup(s: &Shared) -> String {
    let (status, body, cookie) = request(
        s,
        "POST",
        "/api/setup",
        json!({"username":"admin","password":"integration-password-123"}),
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{body}");
    assert!(!cookie.is_empty());
    cookie
}

fn form(url: &str, kind: &str, auth_mode: &str) -> Value {
    json!({"name":"Provider integration","kind":kind,"base_url":url,"auth_mode":auth_mode,"username":"","user_id":"","price_multiplier":7,"notes":"local review","token_type":"Bearer","password":"","access_token":"","refresh_token":""})
}

fn assert_private(value: &Value) {
    let text = value.to_string();
    for secret in [
        "new-password-secret",
        "sub-password-secret",
        "system-token-secret",
        "password-access-secret",
        "direct-access-secret",
        "initial-refresh-secret",
        "rotated-refresh-secret",
        "rotated-access-secret",
        "upstream-cookie-secret",
        "mock-turnstile-proof-never-persist",
        "invalid-turnstile-proof-never-persist",
        OFFICIAL_UPSTREAM_KEY,
    ] {
        assert!(
            !text.contains(secret),
            "public API leaked {secret}: {value}"
        );
    }
    if let Some(object) = value.as_object() {
        for field in ["password", "access_token", "refresh_token", "cookie"] {
            assert!(!object.contains_key(field), "public field {field}: {value}");
        }
    }
}

fn assert_metrics(value: &Value, balance: f64, today: f64, total: f64, recharged: f64) {
    assert_eq!(value["balance"].as_f64(), Some(balance), "{value}");
    assert_eq!(value["today_usage"].as_f64(), Some(today), "{value}");
    assert_eq!(value["total_usage"].as_f64(), Some(total), "{value}");
    assert_eq!(
        value["total_recharged"].as_f64(),
        Some(recharged),
        "{value}"
    );
    assert_eq!(value["currency"], "USD");
}

async fn create_and_refresh(state: &Shared, input: Value, cookie: &str) -> Value {
    let (status, created, _) = request(state, "POST", "/api/providers", input, cookie).await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert_private(&created);
    let id = created["id"].as_str().unwrap();
    let (status, refreshed, _) = request(
        state,
        "POST",
        &format!("/api/providers/{id}/refresh"),
        json!({}),
        cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{refreshed}");
    refreshed
}

#[tokio::test]
async fn newapi_password_cookie_metrics_and_provider_crud() {
    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let (url, mock, _server) = mock_server().await;
    let mut input = form(&url, "newapi", "password");
    input["username"] = json!("new-user");
    input["password"] = json!("new-password-secret");
    let created = create_and_refresh(&state, input.clone(), &cookie).await;
    let id = created["id"].as_str().unwrap();
    assert_eq!(created["status"], "connected");
    assert_eq!(created["has_password"], true);
    assert_eq!(created["price_multiplier"].as_f64(), Some(7.0));
    assert_metrics(&created, 2.0, 0.5, 1.0, 3.0);
    assert_private(&created);
    {
        let calls = mock.calls.lock().unwrap();
        let me = calls.iter().find(|c| c.path == "/api/user/self").unwrap();
        assert_eq!(me.headers["new-api-user"], "42");
        let header = me.headers["cookie"].to_str().unwrap();
        assert!(header.contains("session=upstream-cookie-secret"));
        assert!(header.contains("device=upstream-device"));
        assert!(!header.contains("HttpOnly"));
        assert!(!header.contains("Path="));
        assert_eq!(
            calls
                .iter()
                .find(|c| c.path == "/api/user/login")
                .unwrap()
                .body["username"],
            "new-user"
        );
    }
    let (status, list, _) = request(&state, "GET", "/api/providers", Value::Null, &cookie).await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert_private(&list[1]);
    input["password"] = json!("");
    input["name"] = json!("Edited provider");
    input["notes"] = json!("updated notes");
    let (status, updated, _) = request(
        &state,
        "PUT",
        &format!("/api/providers/{id}"),
        input,
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{updated}");
    assert_eq!(updated["name"], "Edited provider");
    assert_eq!(updated["notes"], "updated notes");
    assert_eq!(updated["has_password"], true);
    let (status, refreshed, _) = request(
        &state,
        "POST",
        &format!("/api/providers/{id}/refresh"),
        json!({}),
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{refreshed}");
    assert_metrics(&refreshed, 2.0, 0.5, 1.0, 3.0);
    assert_eq!(
        request(
            &state,
            "DELETE",
            &format!("/api/providers/{id}"),
            Value::Null,
            &cookie
        )
        .await
        .0,
        StatusCode::OK
    );
    let (_, list, _) = request(&state, "GET", "/api/providers", Value::Null, &cookie).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn newapi_system_token_test_is_authenticated_and_does_not_persist() {
    let (_dir, state) = fixture();
    let (url, mock, _server) = mock_server().await;
    let mut input = form(&url, "newapi", "token");
    input["access_token"] = json!("system-token-secret");
    input["user_id"] = json!("42");
    for (method, path, body) in [
        ("GET", "/api/providers", Value::Null),
        ("POST", "/api/providers", input.clone()),
        ("POST", "/api/providers/test", input.clone()),
        ("PUT", "/api/providers/missing", input.clone()),
        ("POST", "/api/providers/missing/refresh", json!({})),
        ("DELETE", "/api/providers/missing", Value::Null),
    ] {
        assert_eq!(
            request(&state, method, path, body, "").await.0,
            StatusCode::UNAUTHORIZED,
            "{method} {path}"
        );
    }
    assert!(mock.calls.lock().unwrap().is_empty());
    let cookie = setup(&state).await;
    let (status, tested, _) = request(
        &state,
        "POST",
        "/api/providers/test",
        input.clone(),
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{tested}");
    assert_eq!(tested["ok"], true);
    assert_metrics(&tested, 2.0, 0.5, 1.0, 3.0);
    assert_private(&tested);
    let (_, list, _) = request(&state, "GET", "/api/providers", Value::Null, &cookie).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
    let (status, created, _) = request(&state, "POST", "/api/providers", input, &cookie).await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert_eq!(created["has_access_token"], true);
    assert_private(&created);
    let calls = mock.calls.lock().unwrap();
    assert!(!calls.iter().any(|c| c.path == "/api/user/login"));
    let me = calls.iter().find(|c| c.path == "/api/user/self").unwrap();
    assert_eq!(me.headers["authorization"], "Bearer system-token-secret");
    assert_eq!(me.headers["new-api-user"], "42");
}

#[tokio::test]
async fn newapi_pat_without_user_id_and_modern_password_login_keep_legacy_path() {
    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let (url, mock, _server) = mock_server().await;
    let mut pat = form(&url, "newapi", "token");
    pat["user_id"] = json!("");
    pat["access_token"] = json!("nap_system-token-secret");
    let (status, tested, _) =
        request(&state, "POST", "/api/providers/test", pat.clone(), &cookie).await;
    assert_eq!(status, StatusCode::OK, "{tested}");
    assert_eq!(tested["user_id"], "42");
    let provider = create_and_refresh(&state, pat, &cookie).await;
    assert_eq!(provider["status"], "connected");
    assert_eq!(provider["user_id"], "42");

    let mut password = form(&url, "newapi", "password");
    password["username"] = json!("new-user-v2");
    password["password"] = json!("new-password-secret");
    let modern = create_and_refresh(&state, password, &cookie).await;
    assert_eq!(modern["status"], "connected");
    assert_eq!(modern["user_id"], "42");

    let calls = mock.calls.lock().unwrap();
    assert!(calls.iter().any(|call| call.path == "/api/user/self"
        && call.headers.get("authorization").unwrap() == "Bearer nap_system-token-secret"
        && !call.headers.contains_key("new-api-user")));
    assert!(calls.iter().any(|call| call.path == "/api/user/self"
        && call.headers.get("authorization").unwrap() == "Bearer new-login-access-secret"
        && !call.headers.contains_key("new-api-user")));
}

#[tokio::test]
async fn sub2api_password_uses_email_and_reports_fallback_recharge() {
    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let (url, mock, _server) = mock_server().await;
    let mut input = form(&url, "sub2api", "password");
    input["username"] = json!("sub@example.com");
    input["password"] = json!("sub-password-secret");
    let provider = create_and_refresh(&state, input, &cookie).await;
    assert_eq!(provider["status"], "connected");
    assert_metrics(&provider, 12.5, 1.25, 7.5, 20.0);
    assert_eq!(provider["total_recharged_estimated"], true);
    assert_private(&provider);
    let calls = mock.calls.lock().unwrap();
    let login = calls
        .iter()
        .find(|c| c.path == "/api/v1/auth/login")
        .unwrap();
    assert_eq!(login.body["email"], "sub@example.com");
    assert_eq!(login.body["password"], "sub-password-secret");
}

#[tokio::test]
async fn migrated_sub2api_password_sessions_without_tokens_recover_without_turnstile() {
    for previous_status in ["connected", "error"] {
        for operation in ["refresh", "keys", "groups"] {
            let (dir, state) = fixture();
            let cookie = setup(&state).await;
            let (url, mock, _server) = mock_server().await;
            let mut input = form(&url, "sub2api", "password");
            input["username"] = json!("sub@example.com");
            input["password"] = json!("sub-password-secret");
            let (status, tested, _) = request(
                &state,
                "POST",
                "/api/providers/test",
                input.clone(),
                &cookie,
            )
            .await;
            assert_eq!(status, StatusCode::OK, "{tested}");
            let (status, created, _) =
                request(&state, "POST", "/api/providers", input, &cookie).await;
            assert_eq!(status, StatusCode::OK, "{created}");
            assert_eq!(created["has_access_token"], true);
            let id = created["id"].as_str().unwrap().to_owned();

            // v0.12.1 persisted password accounts without the login session.
            state
                .store
                .update(|config| {
                    let provider = config.providers.iter_mut().find(|p| p.id == id).unwrap();
                    provider.access_token.clear();
                    provider.refresh_token.clear();
                    provider.status = previous_status.into();
                    provider.last_error =
                        (previous_status == "error").then(|| "previous refresh failed".into());
                    Ok(())
                })
                .unwrap();
            // Reopening also discards the successful preflight's in-memory cache.
            drop(state);
            let state = new_app(dir.path(), dir.path().join("web")).unwrap();
            let saved = &state.store.config().unwrap().providers[0];
            assert_eq!(saved.status, previous_status);
            assert!(saved.access_token.is_empty());
            assert!(saved.refresh_token.is_empty());
            mock.calls.lock().unwrap().clear();

            let (status, result, _) = request(
                &state,
                if operation == "refresh" {
                    "POST"
                } else {
                    "GET"
                },
                &format!("/api/providers/{id}/{operation}"),
                Value::Null,
                &cookie,
            )
            .await;
            assert_eq!(
                status,
                StatusCode::OK,
                "{previous_status}/{operation}: {result}"
            );
            if operation == "refresh" {
                assert_eq!(result["status"], "connected");
                assert_metrics(&result, 12.5, 1.25, 7.5, 20.0);
            } else if operation == "keys" {
                assert_eq!(result["keys"][0]["id"], "1");
                assert_eq!(result["keys"][0]["available"], true);
            } else {
                assert_eq!(result["groups"][0]["id"], "7");
            }
            assert_private(&result);
            assert_saved_sub_session(
                &state,
                &id,
                "password-access-secret",
                "initial-refresh-secret",
            );
            assert_eq!(mock.refreshes.load(Ordering::SeqCst), 0);
            let calls = mock.calls.lock().unwrap();
            let logins = calls
                .iter()
                .filter(|call| call.path == "/api/v1/auth/login")
                .collect::<Vec<_>>();
            assert_eq!(logins.len(), 1, "{previous_status}/{operation}");
            assert!(logins[0].body.get("turnstile_token").is_none());
            assert_eq!(calls[0].path, "/api/v1/settings/public");
        }
    }
}

fn assert_saved_sub_session(state: &Shared, id: &str, access: &str, refresh: &str) {
    let config = state.store.config().unwrap();
    let provider = config.providers.iter().find(|p| p.id == id).unwrap();
    assert_eq!(
        state.store.unseal(&provider.password).unwrap(),
        "sub-password-secret"
    );
    assert_eq!(state.store.unseal(&provider.access_token).unwrap(), access);
    assert_eq!(
        state.store.unseal(&provider.refresh_token).unwrap(),
        refresh
    );
    assert_private(&serde_json::to_value(config).unwrap());
}

async fn password_key_operations_preserve_rotations(require_turnstile: bool) {
    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let (url, mock, _server) = mock_server().await;
    mock.require_turnstile
        .store(require_turnstile, Ordering::SeqCst);
    let mut input = form(&url, "sub2api", "password");
    input["username"] = json!("sub@example.com");
    input["password"] = json!("sub-password-secret");
    if require_turnstile {
        input["turnstile_token"] = json!("mock-turnstile-proof-never-persist");
    }
    let (status, tested, _) = request(
        &state,
        "POST",
        "/api/providers/test",
        input.clone(),
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{tested}");
    assert_private(&tested);
    let (status, created, _) = request(&state, "POST", "/api/providers", input, &cookie).await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert_private(&created);
    let id = created["id"].as_str().unwrap();
    assert_saved_sub_session(
        &state,
        id,
        "password-access-secret",
        "initial-refresh-secret",
    );

    for (index, operation) in ["keys", "groups", "import"].into_iter().enumerate() {
        let rotation = index + 1;
        mock.minimum_token.store(rotation, Ordering::SeqCst);
        let (method, path, body) = if operation == "import" {
            (
                "POST",
                "/api/accounts".to_owned(),
                json!({"name":"Rotated password account","provider_id":id,"provider_key_id":"1",
                    "endpoint":"","api_key":"","models":["mock-model"],"group_ids":[],"protocols":["responses"],"enabled":true}),
            )
        } else {
            (
                "GET",
                format!("/api/providers/{id}/{operation}"),
                Value::Null,
            )
        };
        let (status, result, _) = request(&state, method, &path, body, &cookie).await;
        assert_eq!(status, StatusCode::OK, "{operation}: {result}");
        assert_private(&result);
        if operation == "keys" {
            assert_eq!(result["keys"][0]["available"], true);
        } else if operation == "groups" {
            assert_eq!(result["groups"][0]["id"], "7");
        } else {
            assert_eq!(result["provider_binding"]["provider_id"], id);
            assert_eq!(result["provider_binding"]["status"], "active");
            let config = state.store.config().unwrap();
            assert_eq!(config.accounts.len(), 1);
            assert_eq!(
                state.store.unseal(&config.accounts[0].api_key).unwrap(),
                OFFICIAL_UPSTREAM_KEY
            );
        }
        assert_eq!(
            mock.refreshes.load(Ordering::SeqCst),
            rotation,
            "{operation}"
        );
        assert_saved_sub_session(
            &state,
            id,
            &format!("rotated-access-secret-{rotation}"),
            &format!("rotated-refresh-secret-{rotation}"),
        );
    }
    let calls = mock.calls.lock().unwrap();
    let logins = calls
        .iter()
        .filter(|call| call.path == "/api/v1/auth/login")
        .collect::<Vec<_>>();
    assert_eq!(
        logins.len(),
        1,
        "key operations must renew the preflight session"
    );
    if require_turnstile {
        assert_eq!(
            logins[0].body["turnstile_token"],
            "mock-turnstile-proof-never-persist"
        );
    } else {
        assert!(logins[0].body.get("turnstile_token").is_none());
    }
    let refreshes = calls
        .iter()
        .filter(|call| call.path == "/api/v1/auth/refresh")
        .collect::<Vec<_>>();
    assert_eq!(refreshes.len(), 3);
    for (index, refresh) in refreshes.iter().enumerate() {
        let expected = if index == 0 {
            "initial-refresh-secret".to_owned()
        } else {
            format!("rotated-refresh-secret-{index}")
        };
        assert_eq!(refresh.body["refresh_token"], expected);
        assert!(refresh.body.get("turnstile_token").is_none());
        assert!(refresh.body.get("password").is_none());
    }
}

#[tokio::test]
async fn sub2api_turnstile_password_keys_groups_and_import_preserve_each_rotation() {
    password_key_operations_preserve_rotations(true).await;
}

#[tokio::test]
async fn sub2api_password_keys_groups_and_import_preserve_rotations_without_turnstile() {
    password_key_operations_preserve_rotations(false).await;
}

#[tokio::test]
async fn sub2api_auth_requirements_exposes_only_public_turnstile_configuration() {
    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let (url, mock, _server) = mock_server().await;
    mock.require_turnstile.store(true, Ordering::SeqCst);
    let mut input = form(&url, "sub2api", "token");
    input["access_token"] = json!("direct-access-secret");
    let (status, created, _) = request(&state, "POST", "/api/providers", input, &cookie).await;
    assert_eq!(status, StatusCode::OK, "{created}");
    let id = created["id"].as_str().unwrap();

    let (status, requirements, _) = request(
        &state,
        "GET",
        &format!("/api/providers/{id}/auth-requirements"),
        Value::Null,
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{requirements}");
    assert_eq!(requirements["turnstile_required"], true);
    assert_eq!(requirements["turnstile_site_key"], "mock-site-key-public");
    assert_private(&requirements);
    let (status, unsaved_requirements, _) = request(
        &state,
        "POST",
        "/api/providers/auth-requirements",
        json!({"kind":"sub2api","base_url":url}),
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{unsaved_requirements}");
    assert_eq!(unsaved_requirements, requirements);
    {
        let calls = mock.calls.lock().unwrap();
        assert!(
            calls
                .iter()
                .any(|call| call.path == "/api/v1/settings/public")
        );
    }

    let (status, newapi_requirements, _) = request(
        &state,
        "POST",
        "/api/providers/auth-requirements",
        json!({"kind":"newapi","base_url":"https://unused.example"}),
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{newapi_requirements}");
    assert_eq!(newapi_requirements["turnstile_required"], false);
    assert_eq!(newapi_requirements["turnstile_site_key"], "");
}

#[tokio::test]
async fn sub2api_password_forwards_turnstile_proof_and_keeps_it_ephemeral() {
    const TURNSTILE_TOKEN: &str = "mock-turnstile-proof-never-persist";
    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let (url, mock, _server) = mock_server().await;
    mock.require_turnstile.store(true, Ordering::SeqCst);
    let mut input = form(&url, "sub2api", "password");
    input["username"] = json!("sub@example.com");
    input["password"] = json!("sub-password-secret");
    input["turnstile_token"] = json!(TURNSTILE_TOKEN);

    let (status, tested, _) = request(
        &state,
        "POST",
        "/api/providers/test",
        input.clone(),
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{tested}");
    assert_eq!(tested["ok"], true);
    assert_metrics(&tested, 12.5, 1.25, 7.5, 20.0);
    assert_private(&tested);
    assert!(!tested.to_string().contains(TURNSTILE_TOKEN));
    assert!(state.store.config().unwrap().providers.is_empty());

    let (status, created, _) =
        request(&state, "POST", "/api/providers", input.clone(), &cookie).await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert_eq!(created["has_access_token"], true);
    assert_eq!(created["has_refresh_token"], true);
    assert_private(&created);
    assert!(!created.to_string().contains(TURNSTILE_TOKEN));
    assert!(
        !serde_json::to_value(state.store.config().unwrap())
            .unwrap()
            .to_string()
            .contains(TURNSTILE_TOKEN)
    );

    let id = created["id"].as_str().unwrap();
    let (status, refreshed, _) = request(
        &state,
        "POST",
        &format!("/api/providers/{id}/refresh"),
        Value::Null,
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{refreshed}");
    assert_eq!(refreshed["status"], "connected");
    assert_private(&refreshed);

    let calls = mock.calls.lock().unwrap();
    let logins = calls
        .iter()
        .filter(|call| call.path == "/api/v1/auth/login")
        .collect::<Vec<_>>();
    assert_eq!(
        logins.len(),
        1,
        "password login should be reused after preflight"
    );
    assert_eq!(logins[0].body["turnstile_token"], TURNSTILE_TOKEN);
}

#[tokio::test]
async fn rejected_turnstile_proofs_do_not_persist_tokens_or_plaintext_credentials() {
    for proof in [None, Some("invalid-turnstile-proof-never-persist")] {
        let (dir, state) = fixture();
        let cookie = setup(&state).await;
        let (url, mock, _server) = mock_server().await;
        mock.require_turnstile.store(true, Ordering::SeqCst);
        let mut input = form(&url, "sub2api", "password");
        input["username"] = json!("sub@example.com");
        input["password"] = json!("sub-password-secret");
        if let Some(proof) = proof {
            input["turnstile_token"] = json!(proof);
        }
        let before = serde_json::to_value(state.store.config().unwrap()).unwrap();
        let (status, rejected, _) = request(
            &state,
            "POST",
            "/api/providers/test",
            input.clone(),
            &cookie,
        )
        .await;
        assert_eq!(status, StatusCode::BAD_GATEWAY, "{rejected}");
        let error = rejected["error"].as_str().unwrap();
        assert!(error.contains("Turnstile"), "{error}");
        assert!(error.contains("不是账号或密码错误"), "{error}");
        assert!(!error.contains("请检查登录信息"), "{error}");
        assert_private(&rejected);
        assert_eq!(
            serde_json::to_value(state.store.config().unwrap()).unwrap(),
            before
        );

        // Saving after a failed preflight must not reuse any staged session.
        let (status, created, _) =
            request(&state, "POST", "/api/providers", input.clone(), &cookie).await;
        assert_eq!(status, StatusCode::OK, "{created}");
        assert_eq!(created["has_password"], true);
        assert_eq!(created["has_access_token"], false);
        assert_eq!(created["has_refresh_token"], false);
        assert_private(&created);
        let id = created["id"].as_str().unwrap();
        input["id"] = json!(id);
        input["password"] = json!("");
        let before = serde_json::to_value(state.store.config().unwrap()).unwrap();
        assert_private(&before);
        let (status, rejected, _) =
            request(&state, "POST", "/api/providers/test", input, &cookie).await;
        assert_eq!(status, StatusCode::BAD_GATEWAY, "{rejected}");
        assert_private(&rejected);
        assert_eq!(
            serde_json::to_value(state.store.config().unwrap()).unwrap(),
            before
        );
        drop(state);
        let reopened = new_app(dir.path(), dir.path().join("web")).unwrap();
        let config = reopened.store.config().unwrap();
        let saved = config.providers.iter().find(|p| p.id == id).unwrap();
        assert!(saved.access_token.is_empty());
        assert!(saved.refresh_token.is_empty());
        assert_eq!(
            reopened.store.unseal(&saved.password).unwrap(),
            "sub-password-secret"
        );
        assert_private(&serde_json::to_value(config).unwrap());
        assert_eq!(mock.refreshes.load(Ordering::SeqCst), 0);
        let calls = mock.calls.lock().unwrap();
        let logins = calls
            .iter()
            .filter(|call| call.path == "/api/v1/auth/login")
            .collect::<Vec<_>>();
        assert_eq!(logins.len(), if proof.is_some() { 2 } else { 0 });
        for login in logins {
            assert_eq!(login.body["turnstile_token"], proof.unwrap());
        }
    }
}

#[tokio::test]
async fn turnstile_proof_is_not_replayed_when_new_login_access_is_rejected() {
    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let (url, mock, _server) = mock_server().await;
    mock.require_turnstile.store(true, Ordering::SeqCst);
    mock.omit_refresh_token.store(true, Ordering::SeqCst);
    mock.expire_login_access.store(true, Ordering::SeqCst);
    mock.minimum_token.store(1, Ordering::SeqCst);
    let mut input = form(&url, "sub2api", "password");
    input["username"] = json!("sub@example.com");
    input["password"] = json!("sub-password-secret");
    input["turnstile_token"] = json!("mock-turnstile-proof-never-persist");
    let (status, rejected, _) =
        request(&state, "POST", "/api/providers/test", input, &cookie).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{rejected}");
    assert_eq!(rejected["error"], "站点认证失败，请检查登录信息或更新令牌");
    assert_private(&rejected);
    assert!(state.store.config().unwrap().providers.is_empty());
    assert_eq!(mock.refreshes.load(Ordering::SeqCst), 0);
    let calls = mock.calls.lock().unwrap();
    let logins = calls
        .iter()
        .filter(|call| call.path == "/api/v1/auth/login")
        .collect::<Vec<_>>();
    assert_eq!(
        logins.len(),
        1,
        "a consumed proof must never authorize another login"
    );
    assert_eq!(
        logins[0].body["turnstile_token"],
        "mock-turnstile-proof-never-persist"
    );
}

#[tokio::test]
async fn expired_password_session_requires_new_turnstile_proof() {
    const TURNSTILE_TOKEN: &str = "mock-turnstile-proof-never-persist";
    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let (url, mock, _server) = mock_server().await;
    mock.require_turnstile.store(true, Ordering::SeqCst);
    mock.omit_refresh_token.store(true, Ordering::SeqCst);
    let mut input = form(&url, "sub2api", "password");
    input["username"] = json!("sub@example.com");
    input["password"] = json!("sub-password-secret");
    input["turnstile_token"] = json!(TURNSTILE_TOKEN);
    let (status, tested, _) = request(
        &state,
        "POST",
        "/api/providers/test",
        input.clone(),
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{tested}");
    let (status, created, _) =
        request(&state, "POST", "/api/providers", input.clone(), &cookie).await;
    assert_eq!(status, StatusCode::OK, "{created}");
    let id = created["id"].as_str().unwrap();

    mock.minimum_token.store(1, Ordering::SeqCst);
    let (status, expired, _) = request(
        &state,
        "POST",
        &format!("/api/providers/{id}/refresh"),
        Value::Null,
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{expired}");
    assert!(expired["error"].as_str().unwrap().contains("Turnstile"));
    let logins_before_reauth = mock
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|call| call.path == "/api/v1/auth/login")
        .count();
    assert_eq!(
        logins_before_reauth, 1,
        "refresh must not retry password login without proof"
    );

    let (status, reauthenticated, _) =
        request(&state, "POST", "/api/providers/test", input, &cookie).await;
    assert_eq!(status, StatusCode::OK, "{reauthenticated}");
    let logins_after_reauth = mock
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|call| call.path == "/api/v1/auth/login")
        .count();
    assert_eq!(
        logins_after_reauth, 2,
        "fresh proof should authorize one new login"
    );
}

fn fixture_script(name: &str) -> String {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
        .to_str()
        .unwrap()
        .to_owned()
}

fn enable_headless_solver(state: &Shared, command: &str) -> tempfile::TempDir {
    let dir = tempfile::tempdir().unwrap();
    let mut settings = state.provider_solver.lock().unwrap();
    settings.headless = true;
    settings.command = Some(command.to_owned());
    settings.cf_solve_bin = None;
    settings.cf_solve_src = None;
    settings.argv_record = Some(dir.path().join("argv.txt").display().to_string());
    dir
}

fn assert_turnstile_not_password(error: &str) {
    assert!(error.contains("Turnstile"), "{error}");
    assert!(error.contains("不是账号或密码错误"), "{error}");
    assert!(!error.contains("请检查登录信息"), "{error}");
    assert!(!error.contains("sub-password-secret"), "{error}");
    assert!(!error.contains("secret-clearance"), "{error}");
    assert!(!error.contains("cf_clearance"), "{error}");
}

#[tokio::test]
async fn headless_sub2api_password_login_uses_mock_turnstile_solver() {
    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let (url, mock, _server) = mock_server().await;
    mock.require_turnstile.store(true, Ordering::SeqCst);
    let record =
        enable_headless_solver(&state, &fixture_script("mock_provider_turnstile_solver.py"));
    let mut input = form(&url, "sub2api", "password");
    input["username"] = json!("sub@example.com");
    input["password"] = json!("sub-password-secret");

    let (status, tested, _) = request(&state, "POST", "/api/providers/test", input, &cookie).await;
    assert_eq!(status, StatusCode::OK, "{tested}");
    assert_eq!(tested["ok"], true);
    assert_private(&tested);
    let argv = std::fs::read_to_string(record.path().join("argv.txt")).unwrap();
    assert!(argv.contains("--url"));
    assert!(argv.contains(&url));
    assert!(argv.contains("--site-key"));
    assert!(argv.contains("mock-site-key-public"));
    assert!(argv.contains(zakoai_proxy::providers::CF_SOLVER_COMMIT));
    assert!(!argv.to_ascii_lowercase().contains("password"), "{argv}");
    assert!(!argv.contains('@'), "{argv}");
    assert!(!argv.contains("sub-password-secret"), "{argv}");
    let calls = mock.calls.lock().unwrap();
    let logins = calls
        .iter()
        .filter(|call| call.path == "/api/v1/auth/login")
        .collect::<Vec<_>>();
    assert_eq!(logins.len(), 1);
    assert_eq!(
        logins[0].body["turnstile_token"],
        "mock-turnstile-proof-never-persist"
    );
    assert_eq!(logins[0].body["password"], "sub-password-secret");
}

#[tokio::test]
async fn headless_sub2api_wrong_password_is_not_a_turnstile_failure() {
    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let (url, mock, _server) = mock_server().await;
    mock.require_turnstile.store(true, Ordering::SeqCst);
    let _record =
        enable_headless_solver(&state, &fixture_script("mock_provider_turnstile_solver.py"));
    let mut input = form(&url, "sub2api", "password");
    input["username"] = json!("sub@example.com");
    input["password"] = json!("wrong-password-secret");

    let (status, rejected, _) =
        request(&state, "POST", "/api/providers/test", input, &cookie).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{rejected}");
    let error = rejected["error"].as_str().unwrap();
    assert_eq!(error, "站点认证失败，请检查登录信息或更新令牌");
    assert!(!error.contains("Turnstile"), "{error}");
    assert!(!error.contains("wrong-password-secret"), "{error}");
    assert_private(&rejected);
}

#[tokio::test]
async fn headless_sub2api_solver_failure_is_turnstile_not_password() {
    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let (url, mock, _server) = mock_server().await;
    mock.require_turnstile.store(true, Ordering::SeqCst);
    let _record = enable_headless_solver(
        &state,
        &fixture_script("mock_provider_turnstile_solver_fail.py"),
    );
    let mut input = form(&url, "sub2api", "password");
    input["username"] = json!("sub@example.com");
    input["password"] = json!("sub-password-secret");

    let (status, rejected, _) =
        request(&state, "POST", "/api/providers/test", input, &cookie).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{rejected}");
    assert_turnstile_not_password(rejected["error"].as_str().unwrap());
    assert!(
        rejected["error"]
            .as_str()
            .unwrap()
            .contains("求解器执行失败")
    );
    let logins = mock
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|call| call.path == "/api/v1/auth/login")
        .count();
    assert_eq!(logins, 0);
}

#[tokio::test]
async fn headless_sub2api_clearance_without_token_is_turnstile_and_not_logged() {
    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let (url, mock, _server) = mock_server().await;
    mock.require_turnstile.store(true, Ordering::SeqCst);
    let dir = tempfile::tempdir().unwrap();
    let fake = dir.path().join("cf-solve");
    std::fs::write(
        &fake,
        "#!/bin/sh\nprintf '%s\\n' 'cookie: cf_clearance=secret-clearance-value-not-a-token'\nprintf '%s\\n' 'user-agent: ExampleAgent'\n",
    )
    .unwrap();
    std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
    let wrapper = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("scripts/provider-turnstile-solver.sh");
    {
        let mut settings = state.provider_solver.lock().unwrap();
        settings.headless = true;
        settings.command = Some(wrapper.display().to_string());
        settings.cf_solve_bin = Some(fake.display().to_string());
        settings.cf_solve_src = None;
        settings.argv_record = None;
    }
    let mut input = form(&url, "sub2api", "password");
    input["username"] = json!("sub@example.com");
    input["password"] = json!("sub-password-secret");

    let (status, rejected, _) =
        request(&state, "POST", "/api/providers/test", input, &cookie).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{rejected}");
    assert_turnstile_not_password(rejected["error"].as_str().unwrap());
    assert!(
        rejected["error"]
            .as_str()
            .unwrap()
            .contains("求解器未返回 Turnstile token")
    );
    let logins = mock
        .calls
        .lock()
        .unwrap()
        .iter()
        .filter(|call| call.path == "/api/v1/auth/login")
        .count();
    assert_eq!(logins, 0);
    let stored = serde_json::to_value(state.store.config().unwrap()).unwrap();
    assert!(!stored.to_string().contains("secret-clearance"));
    assert!(!stored.to_string().contains("cf_clearance"));
}

#[tokio::test]
async fn headless_sub2api_browser_token_skips_solver() {
    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let (url, mock, _server) = mock_server().await;
    mock.require_turnstile.store(true, Ordering::SeqCst);
    let record =
        enable_headless_solver(&state, &fixture_script("mock_provider_turnstile_solver.py"));
    let mut input = form(&url, "sub2api", "password");
    input["username"] = json!("sub@example.com");
    input["password"] = json!("sub-password-secret");
    input["turnstile_token"] = json!("mock-turnstile-proof-never-persist");

    let (status, tested, _) = request(&state, "POST", "/api/providers/test", input, &cookie).await;
    assert_eq!(status, StatusCode::OK, "{tested}");
    assert_private(&tested);
    assert!(!record.path().join("argv.txt").exists());
}

#[tokio::test]
async fn sub2api_refresh_only_rotates_encrypted_credentials_across_reopen() {
    let (dir, state) = fixture();
    let cookie = setup(&state).await;
    let (url, mock, _server) = mock_server().await;
    let mut input = form(&url, "sub2api", "token");
    input["refresh_token"] = json!("initial-refresh-secret");
    let created = create_and_refresh(&state, input.clone(), &cookie).await;
    let id = created["id"].as_str().unwrap().to_owned();
    assert_metrics(&created, 12.5, 1.25, 7.5, 20.0);
    assert_eq!(created["has_access_token"], true);
    assert_eq!(created["has_refresh_token"], true);
    assert_eq!(mock.refreshes.load(Ordering::SeqCst), 1);
    assert_private(&created);
    assert_private(&serde_json::to_value(state.store.config().unwrap()).unwrap());

    input["refresh_token"] = json!("");
    input["name"] = json!("Renamed without credentials");
    let (status, edited, _) = request(
        &state,
        "PUT",
        &format!("/api/providers/{id}"),
        input,
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(edited["has_refresh_token"], true);

    mock.minimum_token.store(2, Ordering::SeqCst);
    let (status, refreshed, _) = request(
        &state,
        "POST",
        &format!("/api/providers/{id}/refresh"),
        json!({}),
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{refreshed}");
    assert!(mock.refreshes.load(Ordering::SeqCst) >= 2);
    assert_private(&refreshed);
    assert_private(&serde_json::to_value(state.store.config().unwrap()).unwrap());
    drop(state);

    let reopened = new_app(dir.path(), dir.path().join("web")).unwrap();
    let (status, _, cookie) = request(
        &reopened,
        "POST",
        "/api/login",
        json!({"username":"admin","password":"integration-password-123"}),
        "",
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let (_, list, _) = request(&reopened, "GET", "/api/providers", Value::Null, &cookie).await;
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert_eq!(list[1]["id"], id);
    assert_eq!(list[1]["name"], "Renamed without credentials");
    mock.minimum_token
        .store(mock.refreshes.load(Ordering::SeqCst) + 1, Ordering::SeqCst);
    let (status, refreshed, _) = request(
        &reopened,
        "POST",
        &format!("/api/providers/{id}/refresh"),
        json!({}),
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{refreshed}");
    assert!(mock.refreshes.load(Ordering::SeqCst) >= 3);
    assert_metrics(&refreshed, 12.5, 1.25, 7.5, 20.0);
    assert_private(&refreshed);
}

#[tokio::test]
async fn changing_site_requires_new_credentials_and_refresh_failure_preserves_metrics() {
    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let (url, mock, _server) = mock_server().await;
    let (other_url, other_mock, _other_server) = mock_server().await;
    let mut input = form(&url, "newapi", "token");
    input["user_id"] = json!("42");
    input["access_token"] = json!("system-token-secret");
    let created = create_and_refresh(&state, input.clone(), &cookie).await;
    let id = created["id"].as_str().unwrap();
    input["access_token"] = json!("");
    input["base_url"] = json!(other_url);
    let (status, rejected, _) = request(
        &state,
        "PUT",
        &format!("/api/providers/{id}"),
        input,
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_REQUEST, "{rejected}");
    assert!(
        other_mock.calls.lock().unwrap().is_empty(),
        "old credentials were sent to a different site"
    );
    let (_, list, _) = request(&state, "GET", "/api/providers", Value::Null, &cookie).await;
    assert_eq!(list[1]["base_url"], url);

    mock.unavailable.store(true, Ordering::SeqCst);
    let (status, failed, _) = request(
        &state,
        "POST",
        &format!("/api/providers/{id}/refresh"),
        json!({}),
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{failed}");
    assert_private(&failed);
    let (_, list, _) = request(&state, "GET", "/api/providers", Value::Null, &cookie).await;
    assert_eq!(list[1]["status"], "error");
    assert!(!list[1]["last_error"].as_str().unwrap().is_empty());
    assert_eq!(list[1]["last_synced_at"], created["last_synced_at"]);
    assert_metrics(&list[1], 2.0, 0.5, 1.0, 3.0);
    assert_private(&list[1]);

    mock.unavailable.store(false, Ordering::SeqCst);
    let (status, restored, _) = request(
        &state,
        "POST",
        &format!("/api/providers/{id}/refresh"),
        json!({}),
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{restored}");
    assert_eq!(restored["status"], "connected");
    assert!(restored["last_error"].is_null());
}

#[tokio::test]
async fn newapi_http_200_authentication_failure_is_not_a_successful_test() {
    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let (url, _mock, _server) = mock_server().await;
    let mut input = form(&url, "newapi", "token");
    input["user_id"] = json!("42");
    input["access_token"] = json!("invalid-system-token");
    let (status, result, _) = request(&state, "POST", "/api/providers/test", input, &cookie).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{result}");
    assert_ne!(result["ok"], true);
    let (_, list, _) = request(&state, "GET", "/api/providers", Value::Null, &cookie).await;
    assert_eq!(list.as_array().unwrap().len(), 1);
}

#[tokio::test]
async fn access_preview_never_renews_and_failed_metrics_keep_saved_rotation() {
    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let (url, mock, _server) = mock_server().await;
    let mut input = form(&url, "sub2api", "token");
    input["access_token"] = json!("direct-access-secret");
    input["refresh_token"] = json!("initial-refresh-secret");
    let created = create_and_refresh(&state, input.clone(), &cookie).await;
    let id = created["id"].as_str().unwrap();
    input["id"] = json!(id);
    input["access_token"] = json!("");
    input["refresh_token"] = json!("");
    mock.minimum_token.store(1, Ordering::SeqCst);
    let (status, failed, _) = request(&state, "POST", "/api/providers/test", input, &cookie).await;
    assert_eq!(status, StatusCode::CONFLICT, "{failed}");
    assert_eq!(mock.refreshes.load(Ordering::SeqCst), 0);
    mock.fail_stats.store(true, Ordering::SeqCst);
    let path = format!("/api/providers/{id}/refresh");
    let (status, failed, _) = request(&state, "POST", &path, json!({}), &cookie).await;
    assert_eq!(status, StatusCode::BAD_GATEWAY, "{failed}");
    assert_eq!(failed["provider"]["state"], "sync_failed");
    assert_metrics(&failed["provider"], 12.5, 1.25, 7.5, 20.0);
    assert_eq!(
        failed["provider"]["last_synced_at"],
        created["last_synced_at"]
    );
    assert_eq!(mock.refreshes.load(Ordering::SeqCst), 1);
    mock.fail_stats.store(false, Ordering::SeqCst);
    mock.minimum_token.store(2, Ordering::SeqCst);
    let (status, refreshed, _) = request(&state, "POST", &path, json!({}), &cookie).await;
    assert_eq!(status, StatusCode::OK, "{refreshed}");
    assert_eq!(mock.refreshes.load(Ordering::SeqCst), 2);
    assert_metrics(&refreshed, 12.5, 1.25, 7.5, 20.0);
}

#[tokio::test]
async fn refresh_only_previews_are_local_and_save_verifies_once() {
    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let (url, mock, _server) = mock_server().await;
    let mut input = form(&url, "sub2api", "token");
    input["refresh_token"] = json!("initial-refresh-secret");
    for _ in 0..2 {
        let (status, out, _) = request(
            &state,
            "POST",
            "/api/providers/test",
            input.clone(),
            &cookie,
        )
        .await;
        assert_eq!(status, StatusCode::CONFLICT, "{out}");
        assert_private(&out);
    }
    assert!(mock.calls.lock().unwrap().is_empty());
    input["verify_on_save"] = json!(true);
    let (status, created, _) =
        request(&state, "POST", "/api/providers", input.clone(), &cookie).await;
    assert_eq!(status, StatusCode::OK, "{created}");
    assert_private(&created);
    assert_metrics(&created, 12.5, 1.25, 7.5, 20.0);
    assert_eq!(created["state"], "connected");
    let id = created["id"].as_str().unwrap();
    input["refresh_token"] = json!("");
    let (status, edited, _) = request(
        &state,
        "PUT",
        &format!("/api/providers/{id}"),
        input,
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{edited}");
    assert_eq!(mock.refreshes.load(Ordering::SeqCst), 1);
    let config = state.store.config().unwrap();
    let saved = config.providers.iter().find(|p| p.id == id).unwrap();
    assert_eq!(
        state.store.unseal(&saved.access_token).unwrap(),
        "rotated-access-secret-1"
    );
    assert_eq!(
        state.store.unseal(&saved.refresh_token).unwrap(),
        "rotated-refresh-secret-1"
    );
    assert_private(&serde_json::to_value(config).unwrap());
}

#[tokio::test]
async fn pasted_refresh_token_in_access_slot_is_not_a_bearer() {
    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let (url, mock, _server) = mock_server().await;
    let mut input = form(&url, "sub2api", "token");
    input["access_token"] = json!("rt_not_a_bearer");
    let (status, _, _) = request(
        &state,
        "POST",
        "/api/providers/test",
        input.clone(),
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert!(mock.calls.lock().unwrap().is_empty());
    input["verify_on_save"] = json!(true);
    let (status, saved, _) = request(&state, "POST", "/api/providers", input, &cookie).await;
    assert_eq!(status, StatusCode::OK, "{saved}");
    assert_eq!(saved["state"], "not_authenticated");
    assert!(!saved.to_string().contains("rt_not_a_bearer"));
    let calls = mock.calls.lock().unwrap();
    assert_eq!(calls.len(), 1);
    assert_eq!(calls[0].path, "/api/v1/auth/refresh");
    assert!(calls[0].headers.get("authorization").is_none());
}

#[tokio::test]
async fn background_worker_updates_balances_without_a_console_and_recovers_on_the_next_tick() {
    use std::time::Duration;
    use tokio::time;
    use zakoai_proxy::providers::{Provider, run_balance_refresh};

    async fn wait_for(state: &Shared, id: &str, matches: impl Fn(&Provider) -> bool) -> Provider {
        time::timeout(Duration::from_secs(8), async {
            loop {
                let p = state
                    .store
                    .config()
                    .unwrap()
                    .providers
                    .into_iter()
                    .find(|p| p.id == id)
                    .unwrap();
                if matches(&p) {
                    break p;
                }
                time::sleep(Duration::from_millis(10)).await;
            }
        })
        .await
        .expect("background refresh did not reach expected state")
    }

    let (_dir, state) = fixture();
    let cookie = setup(&state).await;
    let (good_url, good_site, _s1) = mock_server().await;
    let (bad_url, bad_site, _s2) = mock_server().await;
    let token_form = |url: &str| {
        let mut input = form(url, "newapi", "token");
        input["user_id"] = json!("42");
        input["access_token"] = json!("system-token-secret");
        input
    };
    let prior = create_and_refresh(&state, token_form(&bad_url), &cookie).await;
    let bad_id = prior["id"].as_str().unwrap();
    let (status, good, _) = request(
        &state,
        "POST",
        "/api/providers",
        token_form(&good_url),
        &cookie,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    let good_id = good["id"].as_str().unwrap();
    assert!(good["balance"].is_null());
    state
        .store
        .update(|c| {
            let mut no_credentials = c
                .providers
                .iter()
                .find(|p| p.id == good_id)
                .unwrap()
                .clone();
            no_credentials.id = "no-credentials".into();
            no_credentials.access_token.clear();
            no_credentials.refresh_token.clear();
            c.providers.push(no_credentials);
            Ok(())
        })
        .unwrap();
    assert_eq!(
        request(&state, "POST", "/api/logout", json!({}), &cookie)
            .await
            .0,
        StatusCode::OK
    );
    bad_site.unavailable.store(true, Ordering::SeqCst);
    let worker = Server(tokio::spawn(run_balance_refresh(state.clone())));
    wait_for(&state, good_id, |p| p.metrics.balance == Some(2.0)).await;
    let failed = wait_for(&state, bad_id, |p| p.status == "error").await;
    assert_eq!(failed.metrics.balance, Some(2.0));
    assert_eq!(failed.last_synced_at, prior["last_synced_at"].as_i64());
    assert!(failed.last_error.is_some());
    assert_eq!(
        good_site
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c.path == "/api/user/self")
            .count(),
        1
    );

    good_site.extra_quota.store(18000, Ordering::SeqCst);
    bad_site.unavailable.store(false, Ordering::SeqCst);
    time::pause();
    time::advance(Duration::from_secs(300)).await;
    time::resume(); // use real time for loopback HTTP; only fast-forward the interval
    wait_for(&state, good_id, |p| p.metrics.balance == Some(3.0)).await;
    wait_for(&state, bad_id, |p| {
        p.status == "connected" && p.last_error.is_none()
    })
    .await;
    assert_eq!(
        good_site
            .calls
            .lock()
            .unwrap()
            .iter()
            .filter(|c| c.path == "/api/user/self")
            .count(),
        2
    );
    let config = state.store.config().unwrap();
    let skipped = config
        .providers
        .iter()
        .find(|p| p.id == "no-credentials")
        .unwrap();
    assert!(
        skipped.metrics.balance.is_none()
            && skipped.last_error.is_none()
            && skipped.last_synced_at.is_none()
    );
    drop(worker);
}
