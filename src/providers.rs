//! Independent provider management. Credentials are encrypted at rest and omitted from public APIs.
use crate::{
    ApiError, ApiResult, Shared,
    api::auth,
    bad,
    store::{id, now},
};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

mod balances;
mod newapi;
mod routes;
mod turnstile_solver;
pub(crate) use balances::SessionLocks;
pub use balances::run_balance_refresh;
pub use turnstile_solver::{CF_SOLVER_COMMIT, ProviderSolverSettings, solver_settings_from_env};

pub(crate) const OFFICIAL_PROVIDER_ID: &str = "official-zayuai";
pub(crate) const OFFICIAL_PROVIDER_URL: &str = "https://zakoapi.ai";

// Migrate only the pinned provider. Custom providers and credentials stay intact.
pub(crate) fn migrate_official_domain(config: &mut crate::store::Config) {
    for provider in &mut config.providers {
        if is_official(&provider.id)
            && provider.kind == "sub2api"
            && matches!(
                provider.base_url.trim_end_matches('/'),
                "https://www.zayuapi.com" | "https://zayuapi.com"
            )
        {
            provider.base_url = OFFICIAL_PROVIDER_URL.into();
        }
    }
    for account in &mut config.accounts {
        if !account
            .provider_binding
            .as_ref()
            .is_some_and(|binding| is_official(&binding.provider_id))
        {
            continue;
        }
        let endpoint = account.endpoint.trim_end_matches('/');
        for old in ["https://www.zayuapi.com", "https://zayuapi.com"] {
            if endpoint == old || endpoint == format!("{old}/v1") {
                account.endpoint = format!("{OFFICIAL_PROVIDER_URL}{}", &endpoint[old.len()..]);
                break;
            }
        }
    }
}

pub(crate) fn is_official(provider_id: &str) -> bool {
    provider_id == OFFICIAL_PROVIDER_ID
}

fn official_provider() -> Provider {
    Provider {
        preflight_key: String::new(),
        id: OFFICIAL_PROVIDER_ID.into(),
        name: "杂鱼AI".into(),
        kind: "sub2api".into(),
        base_url: OFFICIAL_PROVIDER_URL.into(),
        gateway_url: String::new(),
        advertised_gateway_url: String::new(),
        authentication_failed: false,
        auth_mode: "password".into(),
        username: String::new(),
        user_id: String::new(),
        password: String::new(),
        access_token: String::new(),
        refresh_token: String::new(),
        token_type: bearer(),
        price_multiplier: one(),
        notes: String::new(),
        metrics: Metrics {
            currency: usd(),
            ..Metrics::default()
        },
        status: "not_authenticated".into(),
        last_error: None,
        last_synced_at: None,
        created_at: 0,
        updated_at: 0,
    }
}

fn require_deletable(provider_id: &str) -> Result<(), ApiError> {
    if is_official(provider_id) {
        return Err(ApiError(
            StatusCode::FORBIDDEN,
            "官方预置服务商不能删除".into(),
        ));
    }
    Ok(())
}

pub(crate) fn require_authenticated(p: &Provider) -> Result<(), ApiError> {
    let missing = if p.auth_mode == "password" {
        p.username.is_empty() || p.password.is_empty()
    } else {
        p.access_token.is_empty() && p.refresh_token.is_empty()
    };
    if missing {
        return Err(ApiError(
            StatusCode::CONFLICT,
            "服务商尚未登录，请先完成站点登录后再读取或创建密钥".into(),
        ));
    }
    Ok(())
}

fn bearer() -> String {
    "Bearer".into()
}
fn one() -> f64 {
    1.0
}
fn usd() -> String {
    "USD".into()
}
fn unverified() -> String {
    "unverified".into()
}
fn input_user_id<'de, D: serde::Deserializer<'de>>(d: D) -> Result<String, D::Error> {
    match Value::deserialize(d)? {
        Value::String(value) => Ok(value),
        Value::Number(value) if value.is_u64() => Ok(value.to_string()),
        Value::Null => Ok(String::new()),
        _ => Err(serde::de::Error::custom(
            "user_id must be a string or positive integer",
        )),
    }
}

#[derive(Clone, Serialize, Deserialize, Default)]
pub struct Metrics {
    pub balance: Option<f64>,
    pub today_usage: Option<f64>,
    pub total_usage: Option<f64>,
    pub total_recharged: Option<f64>,
    #[serde(default)]
    pub total_recharged_estimated: bool,
    #[serde(default = "usd")]
    pub currency: String,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Provider {
    #[serde(skip)]
    preflight_key: String,
    pub id: String,
    pub name: String,
    pub kind: String,
    pub base_url: String,
    #[serde(default)]
    pub gateway_url: String,
    #[serde(default)]
    pub advertised_gateway_url: String,
    #[serde(default)]
    authentication_failed: bool,
    pub auth_mode: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub user_id: String,
    #[serde(default)]
    pub password: String,
    #[serde(default)]
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: String,
    #[serde(default = "bearer")]
    pub token_type: String,
    #[serde(default = "one")]
    pub price_multiplier: f64,
    #[serde(default)]
    pub notes: String,
    #[serde(flatten)]
    pub metrics: Metrics,
    #[serde(default = "unverified")]
    pub status: String,
    pub last_error: Option<String>,
    pub last_synced_at: Option<i64>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Deserialize)]
pub struct Input {
    #[serde(default)]
    pub id: Option<String>,
    pub name: String,
    #[serde(alias = "site_type")]
    pub kind: String,
    pub base_url: String,
    #[serde(default)]
    pub gateway_url: Option<String>,
    #[serde(default)]
    pub verify_on_save: bool,
    pub auth_mode: String,
    #[serde(default, alias = "account")]
    pub username: String,
    #[serde(default, deserialize_with = "input_user_id")]
    pub user_id: String,
    #[serde(default)]
    pub password: String,
    #[serde(default, alias = "system_access_token")]
    pub access_token: String,
    #[serde(default)]
    pub refresh_token: String,
    #[serde(default = "bearer")]
    pub token_type: String,
    #[serde(default = "one", alias = "exchange_rate")]
    pub price_multiplier: f64,
    #[serde(default)]
    pub notes: String,
    /// One-time proof forwarded only to an upstream Sub2API login request.
    #[serde(default)]
    pub turnstile_token: String,
}

fn public(p: &Provider) -> Value {
    let mut v = json!(p);
    let obj = v.as_object_mut().expect("Provider is an object");
    for field in ["password", "access_token", "refresh_token"] {
        obj.remove(field);
    }
    obj.remove("authentication_failed");
    let state = if p.authentication_failed || require_authenticated(p).is_err() {
        "not_authenticated"
    } else if p.status == "connected" {
        "connected"
    } else if p.status == "error" {
        "sync_failed"
    } else {
        "pending"
    };
    obj.insert("state".into(), json!(state));
    obj.insert("endpoint".into(), json!(p.model_gateway()));
    obj.insert("has_password".into(), json!(!p.password.is_empty()));
    obj.insert("has_access_token".into(), json!(!p.access_token.is_empty()));
    obj.insert(
        "has_refresh_token".into(),
        json!(!p.refresh_token.is_empty()),
    );
    let official = is_official(&p.id);
    for field in ["official", "is_official", "pinned"] {
        obj.insert(field.into(), json!(official));
    }
    obj.insert("readonly".into(), json!(false));
    v
}

pub(crate) fn lookup(s: &Shared, provider_id: &str) -> Result<Provider, ApiError> {
    s.store
        .config()?
        .providers
        .into_iter()
        .find(|p| p.id == provider_id)
        .or_else(|| is_official(provider_id).then(official_provider))
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "服务商不存在".into()))
}

fn build(s: &Shared, mut input: Input, existing: Option<&Provider>) -> Result<Provider, ApiError> {
    if input.name.trim().is_empty() || input.name.chars().count() > 100 {
        return Err(bad("名称须为 1 到 100 个字符"));
    }
    if !["sub2api", "newapi"].contains(&input.kind.as_str()) {
        return Err(bad("不支持的服务商类型"));
    }
    if !["password", "token"].contains(&input.auth_mode.as_str()) {
        return Err(bad("不支持的认证方式"));
    }
    let base_url = routes::panel(&input.base_url, &input.kind)?;
    let panel_before = existing.filter(|p| p.kind == input.kind && p.base_url == base_url);
    let mut gateway_url = String::new();
    let mut advertised_gateway_url = String::new();
    if input.kind == "sub2api" {
        if let Some(old) = panel_before {
            gateway_url.clone_from(&old.gateway_url);
            advertised_gateway_url.clone_from(&old.advertised_gateway_url);
        }
        if let Some(raw) = input.gateway_url.as_deref() {
            gateway_url = if raw.trim().is_empty() {
                String::new()
            } else {
                routes::gateway(raw)?
            };
        }
        if input.auth_mode == "token" && input.access_token.trim().starts_with("rt_") {
            if input.refresh_token.trim().is_empty() {
                input.refresh_token = std::mem::take(&mut input.access_token);
            }
            input.access_token.clear();
        }
    }
    if input.auth_mode == "password" {
        input.access_token.clear();
        input.refresh_token.clear();
    }
    if input.auth_mode == "token" {
        if input
            .access_token
            .trim()
            .to_ascii_lowercase()
            .starts_with("sk-")
        {
            return Err(bad("请使用站点登录令牌，不能使用 sk- 模型 API 密钥"));
        }
        if [&input.access_token, &input.refresh_token, &input.user_id]
            .iter()
            .any(|v| v.trim().chars().any(char::is_control))
        {
            return Err(bad("登录令牌或用户 ID 含无效字符"));
        }
    }
    if existing.is_some_and(|p| is_official(&p.id))
        && (input.name.trim() != "杂鱼AI"
            || base_url != OFFICIAL_PROVIDER_URL
            || !gateway_url.is_empty()
            || input.kind != "sub2api")
    {
        return Err(bad("官方服务商名称、站点地址和平台类型不可修改"));
    }
    if !input.price_multiplier.is_finite()
        || input.price_multiplier <= 0.0
        || input.price_multiplier > 1_000_000.0
    {
        return Err(bad("充值倍率须为正数且不超过 1000000"));
    }
    if input.notes.chars().count() > 2000 || input.username.len() > 254 || input.user_id.len() > 128
    {
        return Err(bad("备注或账号信息过长"));
    }
    if [
        &input.password,
        &input.access_token,
        &input.refresh_token,
        &input.turnstile_token,
    ]
    .iter()
    .any(|v| v.len() > 16384)
    {
        return Err(bad("认证凭据过长"));
    }
    let username = input.username.trim().to_owned();
    let same_identity = existing.is_some_and(|p| {
        p.kind == input.kind
            && p.base_url == base_url
            && p.auth_mode == input.auth_mode
            && p.username == username
            && (input.auth_mode != "token" || p.user_id == input.user_id.trim())
    });
    let secret = |plain: &str, old: Option<&str>| -> Result<String, ApiError> {
        if !plain.is_empty() {
            Ok(s.store.seal(plain)?)
        } else if same_identity {
            Ok(old.unwrap_or_default().to_owned())
        } else {
            Ok(String::new())
        }
    };
    let mut p = Provider {
        preflight_key: String::new(),
        id: existing.map(|p| p.id.clone()).unwrap_or_else(id),
        name: input.name.trim().into(),
        kind: input.kind,
        base_url,
        gateway_url,
        advertised_gateway_url,
        authentication_failed: false,
        auth_mode: input.auth_mode,
        username,
        user_id: input.user_id.trim().into(),
        password: secret(&input.password, existing.map(|p| p.password.as_str()))?,
        access_token: secret(
            input.access_token.trim(),
            existing.map(|p| p.access_token.as_str()),
        )?,
        refresh_token: secret(
            input.refresh_token.trim(),
            existing.map(|p| p.refresh_token.as_str()),
        )?,
        token_type: input.token_type.trim().into(),
        price_multiplier: input.price_multiplier,
        notes: input.notes,
        metrics: Metrics {
            currency: usd(),
            ..Metrics::default()
        },
        status: unverified(),
        last_error: None,
        last_synced_at: None,
        created_at: existing
            .map(|p| p.created_at)
            .filter(|t| *t > 0)
            .unwrap_or_else(now),
        updated_at: now(),
    };
    if p.token_type.is_empty() {
        p.token_type = bearer();
    }
    // A new token never inherits the other half of the previous session.
    if p.kind == "sub2api" && p.auth_mode == "token" {
        if !input.refresh_token.trim().is_empty() && input.access_token.trim().is_empty() {
            p.access_token.clear();
        }
        if !input.access_token.trim().is_empty() && input.refresh_token.trim().is_empty() {
            p.refresh_token.clear();
        }
    }
    if !valid_token_type(&p.token_type) {
        return Err(bad("Token Type 格式无效"));
    }
    // A newly entered password must perform a fresh upstream login. A blank
    // password in an unchanged edit keeps the encrypted session established by
    // the previous successful Turnstile preflight.
    if p.auth_mode == "password" && !input.password.is_empty() {
        p.access_token.clear();
        p.refresh_token.clear();
    }
    if p.auth_mode == "password" {
        if p.username.is_empty() || p.password.is_empty() {
            return Err(bad("请输入账号和密码；更换站点或认证方式后须重新输入凭据"));
        }
    } else {
        p.password.clear();
        if p.access_token.is_empty() && !(p.kind == "sub2api" && !p.refresh_token.is_empty()) {
            return Err(bad("请输入站点访问令牌；Sub2API 也可仅使用 Refresh Token"));
        }
        if p.kind == "newapi" {
            let access = decrypt(s, &p.access_token).map_err(|error| bad(&error.message))?;
            if !access.starts_with("nap_") && (p.user_id.is_empty() || p.user_id == "0") {
                return Err(bad(
                    "旧版 NewAPI 令牌认证需要有效的用户 ID；新版 nap_ 令牌可留空",
                ));
            }
        }
        if p.kind == "newapi" {
            p.refresh_token.clear();
        }
    }
    if same_identity
        && input.password.is_empty()
        && input.access_token.is_empty()
        && input.refresh_token.is_empty()
        && let Some(old) = existing
    {
        p.metrics = old.metrics.clone();
        p.status = old.status.clone();
        p.authentication_failed = old.authentication_failed;
        p.last_error = old.last_error.clone();
        p.last_synced_at = old.last_synced_at;
    }
    p.preflight_key = connection_key(s, &p).map_err(|error| bad(&error.message))?;
    if p.kind == "sub2api" && p.auth_mode == "password" {
        let mut cached = s
            .provider_preflights
            .lock()
            .map_err(|_| bad("服务商预检缓存不可用"))?;
        cached.retain(|_, (expires, _)| *expires > now());
        if let Some((_, staged)) = cached.get(&p.preflight_key) {
            p.access_token = staged.access_token.clone();
            p.refresh_token = staged.refresh_token.clone();
            p.token_type = staged.token_type.clone();
        }
    }
    Ok(p)
}

pub async fn list(State(s): State<Shared>, h: HeaderMap) -> ApiResult<Value> {
    auth(&s, &h)?;
    let config = s.store.config()?;
    let official = config
        .providers
        .iter()
        .find(|p| is_official(&p.id))
        .cloned()
        .unwrap_or_else(official_provider);
    let mut providers = vec![public(&official)];
    providers.extend(
        config
            .providers
            .iter()
            .filter(|p| !is_official(&p.id))
            .map(public),
    );
    Ok(Json(Value::Array(providers)))
}

/// Read only the upstream's public CAPTCHA configuration. The site key is
/// public configuration; no upstream secret or user credential is returned.
#[derive(Deserialize)]
pub struct AuthRequirementsInput {
    pub kind: String,
    pub base_url: String,
}

fn probe_provider(kind: &str, base_url: &str) -> Result<Provider, ApiError> {
    if !["sub2api", "newapi"].contains(&kind) {
        return Err(bad("不支持的服务商类型"));
    }
    let mut provider = official_provider();
    provider.id = "auth-requirements-probe".into();
    provider.kind = kind.into();
    provider.base_url = routes::panel(base_url, kind)?;
    Ok(provider)
}

async fn read_auth_requirements(s: &Shared, provider: &Provider) -> Result<Value, ApiError> {
    if provider.kind != "sub2api" {
        return Ok(json!({
            "turnstile_required": false,
            "turnstile_site_key": ""
        }));
    }
    let data = routes::public_settings(s, provider)
        .await
        .map_err(|e| ApiError(StatusCode::BAD_GATEWAY, e.message))?;
    let enabled = data
        .get("turnstile_enabled")
        .and_then(|value| {
            value
                .as_bool()
                .or_else(|| value.as_str().and_then(|value| value.parse::<bool>().ok()))
        })
        .unwrap_or(false);
    let site_key = data
        .get("turnstile_site_key")
        .and_then(Value::as_str)
        .unwrap_or_default()
        .trim()
        .to_owned();
    Ok(json!({
        "turnstile_required": enabled,
        "turnstile_site_key": site_key,
    }))
}

pub async fn auth_requirements(
    State(s): State<Shared>,
    h: HeaderMap,
    Path(provider_id): Path<String>,
) -> ApiResult<Value> {
    auth(&s, &h)?;
    let provider = lookup(&s, &provider_id)?;
    Ok(Json(read_auth_requirements(&s, &provider).await?))
}

pub async fn auth_requirements_input(
    State(s): State<Shared>,
    h: HeaderMap,
    Json(input): Json<AuthRequirementsInput>,
) -> ApiResult<Value> {
    auth(&s, &h)?;
    let provider = probe_provider(&input.kind, &input.base_url)?;
    Ok(Json(read_auth_requirements(&s, &provider).await?))
}

pub async fn create(
    State(s): State<Shared>,
    h: HeaderMap,
    Json(input): Json<Input>,
) -> ApiResult<Value> {
    auth(&s, &h)?;
    let verify = input.verify_on_save
        || (input.auth_mode == "token" && input.access_token.trim().starts_with("rt_"));
    let proof = input.turnstile_token.clone();
    let p = build(&s, input, None)?;
    let session = s.provider_sessions.lock(&p.id).await;
    s.store.update(|c| {
        c.providers.push(p.clone());
        Ok(())
    })?;
    let saved = if verify {
        verify_saved(s, p, Some(proof), session).await?
    } else {
        p
    };
    Ok(Json(public(&saved)))
}

pub async fn edit(
    State(s): State<Shared>,
    h: HeaderMap,
    Path(provider_id): Path<String>,
    Json(input): Json<Input>,
) -> ApiResult<Value> {
    auth(&s, &h)?;
    let session = s.provider_sessions.lock(&provider_id).await;
    let old = lookup(&s, &provider_id)?;
    let verify = input.verify_on_save
        || (input.auth_mode == "token" && input.access_token.trim().starts_with("rt_"));
    let proof = input.turnstile_token.clone();
    let p = build(&s, input, Some(&old))?;
    let identity_changed = p.base_url != old.base_url
        || p.kind != old.kind
        || p.auth_mode != old.auth_mode
        || p.username != old.username
        || (p.auth_mode == "token" && p.user_id != old.user_id);
    s.store.update(|c| {
        if let Some(stored) = c.providers.iter_mut().find(|p| p.id == provider_id) {
            if !same_connection(stored, &old) {
                return Err("服务商登录信息已更改，请重新打开编辑".into());
            }
            *stored = p.clone();
        } else if is_official(&provider_id) && old.created_at == 0 {
            c.providers.push(p.clone());
        } else {
            return Err("服务商不存在".into());
        }
        if !identity_changed {
            p.update_bound_routes(&old, &mut c.accounts);
        } else {
            for account in &mut c.accounts {
                if let Some(binding) = account
                    .provider_binding
                    .as_mut()
                    .filter(|binding| binding.provider_id == provider_id)
                {
                    binding.status = "provider_changed".into();
                    binding.last_synced_at = now();
                    account.api_key.clear();
                }
            }
        }
        Ok(())
    })?;
    let saved = if verify {
        verify_saved(s, p, Some(proof), session).await?
    } else {
        p
    };
    Ok(Json(public(&saved)))
}

pub async fn delete(
    State(s): State<Shared>,
    h: HeaderMap,
    Path(provider_id): Path<String>,
) -> ApiResult<Value> {
    auth(&s, &h)?;
    require_deletable(&provider_id)?;
    lookup(&s, &provider_id)?;
    s.store.update(|c| {
        c.providers.retain(|p| p.id != provider_id);
        for account in &mut c.accounts {
            if let Some(binding) = account
                .provider_binding
                .as_mut()
                .filter(|b| b.provider_id == provider_id)
            {
                binding.status = "provider_missing".into();
                binding.last_synced_at = now();
                account.api_key.clear();
            }
        }
        Ok(())
    })?;
    Ok(Json(json!({"ok":true})))
}

#[derive(Debug, Default)]
pub(crate) struct RemoteError {
    pub(crate) message: String,
    // Only retry an expired access credential, never a refusal or a revoked session.
    pub(crate) unauthorized: bool,
    pub(crate) status: Option<StatusCode>,
    login_failed: bool,
}
impl RemoteError {
    pub(crate) fn invalid(path: &str) -> Self {
        Self {
            message: format!("站点返回的数据无效（{path}）"),
            ..Self::default()
        }
    }
    pub(crate) fn can_relogin(&self) -> bool {
        self.unauthorized || self.login_failed
    }
    fn login(message: &str) -> Self {
        Self {
            message: message.into(),
            login_failed: true,
            ..Self::default()
        }
    }
    fn response(status: StatusCode, body: &Value, path: &str) -> Option<Self> {
        let code = body["code"]
            .as_i64()
            .or_else(|| body["code"].as_str()?.parse().ok());
        let reason = body["reason"]
            .as_str()
            .or_else(|| body["code"].as_str())
            .unwrap_or_default();
        let operation = path.split('?').next().unwrap_or(path);
        let unauthorized = status == StatusCode::UNAUTHORIZED || code == Some(401);
        // Never return a remote message: some sites echo the submitted login.
        let error = match reason {
            "REFRESH_TOKEN_INVALID" | "REFRESH_TOKEN_REUSED" => {
                Self::login("Refresh Token 无效或已被使用，请在站点重新登录后更新")
            }
            "REFRESH_TOKEN_EXPIRED" => Self::login("Refresh Token 已过期，请在站点重新登录后更新"),
            "SESSION_BINDING_MISMATCH" => {
                Self::login("站点会话绑定了原登录环境，请改用站点支持的登录方式")
            }
            "TOKEN_REVOKED" => Self::login("站点已撤销此会话，请重新登录"),
            "ACCESS_TOKEN_EXPIRED" => Self::login("New API 访问令牌已过期，请更新令牌"),
            "ACCESS_TOKEN_LEGACY_RETIRED" => {
                Self::login("站点已停用旧版系统令牌，请使用 nap_ 个人访问令牌")
            }
            "ACCESS_TOKEN_SCOPE_DENIED" => {
                let scope = body["message_params"]["scope"]
                    .as_str()
                    .filter(|v| {
                        !v.is_empty()
                            && v.len() <= 64
                            && v.bytes().all(|b| {
                                b.is_ascii_lowercase() || b.is_ascii_digit() || b"_:-.".contains(&b)
                            })
                    })
                    .unwrap_or("所需");
                Self {
                    message: format!("New API 令牌缺少 {scope} 权限（{operation}）"),
                    ..Self::default()
                }
            }
            "TURNSTILE_VERIFICATION_FAILED" => turnstile_not_passed("上游拒绝了 Turnstile 校验"),
            _ if path == "/api/v1/auth/login" && signals_turnstile(body) => {
                turnstile_not_passed("上游拒绝了 Turnstile 校验")
            }
            _ if unauthorized && path == "/api/v1/auth/refresh" => {
                Self::login("Refresh Token 无效或已被使用，请在站点重新登录后更新")
            }
            _ if status == StatusCode::FORBIDDEN
                && matches!(path, "/api/v1/auth/login" | "/api/user/login") =>
            {
                Self::login("站点认证失败，请检查登录信息或更新令牌")
            }
            _ if unauthorized => Self {
                unauthorized: true,
                ..Self::login("站点认证失败，请检查登录信息或更新令牌")
            },
            _ if !status.is_success() => Self {
                message: format!("站点返回 HTTP {}（{operation}）", status.as_u16()),
                ..Self::default()
            },
            _ if body["success"] == false || code.is_some_and(|v| v != 0 && v != 200) => Self {
                message: format!("站点拒绝了请求，请检查账号权限与登录信息（{operation}）"),
                login_failed: matches!(
                    path,
                    "/api/user/login" | "/api/v1/auth/login" | "/api/user/self"
                ),
                ..Self::default()
            },
            _ => return None,
        };
        Some(Self {
            status: Some(status),
            ..error
        })
    }
}
pub(crate) struct RemoteResponse {
    pub(crate) data: Value,
    pub(crate) envelope: Value,
    pub(crate) headers: HeaderMap,
}

pub(crate) async fn request(
    s: &Shared,
    p: &Provider,
    path: &str,
    headers: &HeaderMap,
    body: Option<Value>,
) -> Result<RemoteResponse, RemoteError> {
    let url = format!("{}{path}", p.base_url);
    let builder = if let Some(body) = body {
        s.client.post(&url).json(&body)
    } else {
        s.client.get(&url)
    };
    let mut response = builder
        .header("accept", "application/json")
        .headers(headers.clone())
        .timeout(std::time::Duration::from_secs(20))
        .send()
        .await
        .map_err(|e| RemoteError {
            message: if e.is_timeout() {
                "站点请求超时".into()
            } else if e.is_connect() {
                "无法连接站点，请检查地址和网络".into()
            } else {
                "站点请求失败，请检查网络和 TLS 配置".into()
            },
            ..RemoteError::default()
        })?;
    let status = response.status();
    let response_headers = response.headers().clone();
    let mut bytes = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| RemoteError::invalid(path))?
    {
        if bytes.len() + chunk.len() > 2 * 1024 * 1024 {
            return Err(RemoteError::invalid(path));
        }
        bytes.extend_from_slice(&chunk);
    }
    let value: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
    if path == "/api/v1/auth/login" && !value.is_object() && turnstile_challenge_body(&bytes) {
        return Err(turnstile_not_passed("上游返回了 Turnstile 挑战页"));
    }
    if let Some(mut error) = RemoteError::response(status, &value, path) {
        if status == StatusCode::FORBIDDEN
            && p.kind == "newapi"
            && p.auth_mode == "token"
            && value.get("code").is_none()
            && decrypt(s, &p.access_token).is_ok_and(|token| token.starts_with("nap_"))
            && let Some(scope) = newapi::required_scope(path)
        {
            error.message = format!("New API 令牌缺少 {scope} 权限");
        }
        return Err(error);
    }
    if !value.is_object() {
        return Err(RemoteError::invalid(path));
    }
    let data = value.get("data").cloned().unwrap_or_else(|| value.clone());
    Ok(RemoteResponse {
        data,
        envelope: value,
        headers: response_headers,
    })
}

pub(crate) fn number(data: &Value, keys: &[&str]) -> Option<f64> {
    keys.iter().find_map(|key| {
        data.get(*key)
            .and_then(|v| {
                v.as_f64()
                    .or_else(|| v.as_str().and_then(|v| v.parse().ok()))
            })
            .filter(|v: &f64| v.is_finite())
    })
}
pub(crate) fn text(data: &Value, keys: &[&str]) -> Option<String> {
    keys.iter().find_map(|key| {
        data.get(*key)
            .and_then(|v| {
                v.as_str()
                    .map(str::to_owned)
                    .or_else(|| v.as_u64().map(|n| n.to_string()))
            })
            .filter(|v| !v.is_empty())
    })
}
fn valid_token_type(value: &str) -> bool {
    value.len() <= 32
        && value
            .as_bytes()
            .first()
            .is_some_and(u8::is_ascii_alphabetic)
        && value
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-')
}

pub(crate) fn insert_header(
    headers: &mut HeaderMap,
    key: &'static str,
    value: &str,
) -> Result<(), RemoteError> {
    headers.insert(
        key,
        value.parse().map_err(|_| RemoteError {
            message: "认证凭据含无效字符".into(),
            ..RemoteError::default()
        })?,
    );
    Ok(())
}
pub(crate) fn decrypt(s: &Shared, value: &str) -> Result<String, RemoteError> {
    if value.is_empty() {
        return Ok(String::new());
    }
    s.store.unseal(value).map_err(|_| RemoteError {
        message: "无法读取已保存的凭据，请重新输入".into(),
        ..RemoteError::default()
    })
}
fn save_token(s: &Shared, value: &str) -> Result<String, RemoteError> {
    s.store.seal(value).map_err(|_| RemoteError {
        message: "无法加密站点凭据".into(),
        ..RemoteError::default()
    })
}

pub(crate) async fn sub_refresh(s: &Shared, p: &mut Provider) -> Result<String, RemoteError> {
    let refresh_token = decrypt(s, &p.refresh_token)?;
    if refresh_token.is_empty() {
        return Err(RemoteError {
            message: "访问令牌已过期，请重新输入".into(),
            unauthorized: true,
            ..RemoteError::default()
        });
    }
    let response = request(
        s,
        p,
        "/api/v1/auth/refresh",
        &HeaderMap::new(),
        Some(json!({"refresh_token":refresh_token})),
    )
    .await?;
    let access = text(&response.data, &["access_token", "accessToken"])
        .filter(|v| !v.starts_with("rt_"))
        .ok_or_else(|| RemoteError::invalid("/api/v1/auth/refresh"))?;
    p.access_token = save_token(s, &access)?;
    if let Some(refresh) = text(&response.data, &["refresh_token", "refreshToken"]) {
        p.refresh_token = save_token(s, &refresh)?;
    }
    if let Some(kind) =
        text(&response.data, &["token_type", "tokenType"]).filter(|v| valid_token_type(v))
    {
        p.token_type = kind;
    }
    Ok(access)
}

async fn sub_metrics(
    s: &Shared,
    p: &Provider,
    headers: &HeaderMap,
) -> Result<Metrics, RemoteError> {
    let me = match request(s, p, "/api/v1/user/profile", headers, None).await {
        Ok(profile) if profile.data.get("balance").is_some() => profile.data,
        Err(e)
            if !matches!(
                e.status,
                Some(StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED)
            ) =>
        {
            return Err(e);
        }
        _ => request(s, p, "/api/v1/auth/me", headers, None).await?.data,
    };
    let stats = request(s, p, "/api/v1/usage/dashboard/stats", headers, None)
        .await?
        .data;
    let balance =
        number(&me, &["balance"]).ok_or_else(|| RemoteError::invalid("/api/v1/auth/me"))?;
    if !stats.is_object() {
        return Err(RemoteError::invalid("/api/v1/usage/dashboard/stats"));
    }
    let today = number(&stats, &["today_actual_cost", "today_cost"]);
    let total = number(&stats, &["total_actual_cost", "total_cost"]);
    let reported_recharged = number(&me, &["total_recharged"]);
    let estimated = reported_recharged.is_none() && total.is_some();
    let recharged = if estimated {
        total.map(|v| v + balance)
    } else {
        reported_recharged
    };
    Ok(Metrics {
        balance: Some(balance),
        today_usage: today,
        total_usage: total,
        total_recharged: recharged,
        total_recharged_estimated: estimated,
        currency: usd(),
    })
}

fn turnstile_not_passed(detail: &str) -> RemoteError {
    RemoteError {
        message: format!("Cloudflare Turnstile 未通过。这不是账号或密码错误。（{detail}）"),
        unauthorized: true,
        ..RemoteError::default()
    }
}

fn signals_turnstile(body: &Value) -> bool {
    if body["reason"]
        .as_str()
        .is_some_and(|value| value.eq_ignore_ascii_case("TURNSTILE_VERIFICATION_FAILED"))
    {
        return true;
    }
    matches!(
        body["message"].as_str(),
        Some(message)
            if message.len() <= 180
                && !message.chars().any(char::is_control)
                && message.to_ascii_lowercase().contains("turnstile")
    )
}

fn turnstile_challenge_body(bytes: &[u8]) -> bool {
    let sample = &bytes[..bytes.len().min(8192)];
    let lower = sample.to_ascii_lowercase();
    [
        b"turnstile".as_slice(),
        b"cf-challenge",
        b"cf-mitigated",
        b"just a moment",
    ]
    .iter()
    .any(|marker| lower.windows(marker.len()).any(|window| window == *marker))
}

pub(crate) async fn sub_password_login(
    s: &Shared,
    p: &mut Provider,
    turnstile_token: Option<&str>,
) -> Result<String, RemoteError> {
    let supplied = turnstile_token
        .map(str::trim)
        .filter(|token| !token.is_empty())
        .map(str::to_owned);
    let mut headers = HeaderMap::new();
    let token = if let Some(token) = supplied {
        Some(token)
    } else {
        let requirements = read_auth_requirements(s, p)
            .await
            .map_err(|error| RemoteError {
                message: error.1,
                ..RemoteError::default()
            })?;
        if requirements["turnstile_required"] == true {
            let settings = s
                .provider_solver
                .lock()
                .unwrap_or_else(|error| error.into_inner())
                .clone();
            if !settings.headless {
                return Err(turnstile_not_passed("服务端有 DISPLAY，请在浏览器完成验证"));
            }
            if settings.command.is_none() {
                return Err(turnstile_not_passed(
                    "未配置 ZAKO_PROVIDER_TURNSTILE_SOLVER",
                ));
            }
            let site_key = requirements["turnstile_site_key"]
                .as_str()
                .unwrap_or_default()
                .trim();
            if !turnstile_solver::valid_site_key(site_key) {
                return Err(turnstile_not_passed("站点未返回可用的 Turnstile 站点密钥"));
            }
            match turnstile_solver::solve(&settings, &p.base_url, site_key).await {
                Ok(solved) => {
                    let Some(token) = solved.token else {
                        return Err(turnstile_not_passed("求解器未返回 Turnstile token"));
                    };
                    if let Some(cookie) = solved.cookie.as_deref() {
                        insert_header(&mut headers, "cookie", cookie)
                            .map_err(|_| turnstile_not_passed("求解器执行失败"))?;
                    }
                    Some(token)
                }
                Err(turnstile_solver::SolverFail::BadOutput) => {
                    return Err(turnstile_not_passed("求解器未返回 Turnstile token"));
                }
                Err(turnstile_solver::SolverFail::Failed) => {
                    return Err(turnstile_not_passed("求解器执行失败"));
                }
            }
        } else {
            None
        }
    };
    let password = decrypt(s, &p.password)?;
    let mut body = json!({"email":p.username,"password":password});
    if let Some(token) = token.as_deref() {
        body["turnstile_token"] = json!(token);
    }
    let login = request(s, p, "/api/v1/auth/login", &headers, Some(body)).await?;
    if login.data["requires_2fa"] == true {
        return Err(RemoteError::login(
            "站点要求二次验证，请在站点登录后使用令牌",
        ));
    }
    let access = text(&login.data, &["access_token", "accessToken"])
        .filter(|v| !v.starts_with("rt_"))
        .ok_or_else(|| RemoteError::invalid("/api/v1/auth/login"))?;
    p.access_token = save_token(s, &access)?;
    if let Some(refresh) = text(&login.data, &["refresh_token", "refreshToken"]) {
        p.refresh_token = save_token(s, &refresh)?;
    } else {
        p.refresh_token.clear();
    }
    if let Some(kind) =
        text(&login.data, &["token_type", "tokenType"]).filter(|v| valid_token_type(v))
    {
        p.token_type = kind;
    }
    Ok(access)
}

// Entries saved before 0.15 may have a refresh credential in the access slot.
pub(crate) fn normalize_sub_token(s: &Shared, p: &mut Provider) -> Result<(), RemoteError> {
    if p.kind == "sub2api" && decrypt(s, &p.access_token)?.starts_with("rt_") {
        if p.refresh_token.is_empty() {
            p.refresh_token = std::mem::take(&mut p.access_token);
        }
        p.access_token.clear();
    }
    Ok(())
}

async fn fetch_sub(
    s: &Shared,
    p: &mut Provider,
    turnstile_token: Option<&str>,
) -> Result<Metrics, RemoteError> {
    let mut access;
    let mut refreshed = false;
    let mut logged_in = false;
    if p.auth_mode == "password" {
        access = decrypt(s, &p.access_token)?;
        if access.is_empty() && !p.refresh_token.is_empty() {
            match sub_refresh(s, p).await {
                Ok(token) => {
                    access = token;
                    refreshed = true;
                }
                Err(error) if error.can_relogin() => {
                    access = sub_password_login(s, p, turnstile_token).await?;
                    logged_in = true;
                }
                Err(error) => return Err(error),
            }
        }
        if access.is_empty() {
            access = sub_password_login(s, p, turnstile_token).await?;
            logged_in = true;
        }
    } else {
        access = decrypt(s, &p.access_token)?;
    }
    if access.is_empty() {
        access = sub_refresh(s, p).await?;
        refreshed = true;
    }
    let mut headers = HeaderMap::new();
    insert_header(
        &mut headers,
        "authorization",
        &format!("{} {access}", p.token_type),
    )?;
    match sub_metrics(s, p, &headers).await {
        Err(error)
            if error.can_relogin() && !p.refresh_token.is_empty() && !refreshed && !logged_in =>
        {
            access = match sub_refresh(s, p).await {
                Ok(token) => token,
                Err(refresh_error) if refresh_error.can_relogin() && p.auth_mode == "password" => {
                    sub_password_login(s, p, turnstile_token).await?
                }
                Err(refresh_error) => return Err(refresh_error),
            };
            insert_header(
                &mut headers,
                "authorization",
                &format!("{} {access}", p.token_type),
            )?;
            sub_metrics(s, p, &headers).await
        }
        Err(error) if error.can_relogin() && p.auth_mode == "password" && !logged_in => {
            access = sub_password_login(s, p, turnstile_token).await?;
            insert_header(
                &mut headers,
                "authorization",
                &format!("{} {access}", p.token_type),
            )?;
            sub_metrics(s, p, &headers).await
        }
        result => result,
    }
}

pub(crate) async fn new_auth_headers(
    s: &Shared,
    p: &mut Provider,
) -> Result<HeaderMap, RemoteError> {
    let mut headers = HeaderMap::new();
    if p.auth_mode == "password" {
        let body = newapi::login_body(s, p).await?;
        let login = request(s, p, "/api/user/login", &HeaderMap::new(), Some(body)).await?;
        if login.data["require_verification"] == true || login.data["require_2fa"] == true {
            return Err(RemoteError::login(
                "New API 要求二次验证，请使用个人访问令牌登录",
            ));
        }
        if let Some(access) = text(&login.data, &["access_token", "accessToken"]) {
            p.user_id = text(&login.data["user"], &["id", "user_id", "userId"])
                .or_else(|| text(&login.data, &["id", "user_id", "userId"]))
                .unwrap_or_default();
            let scheme = login.data["token_type"]
                .as_str()
                .filter(|v| valid_token_type(v))
                .unwrap_or("Bearer");
            insert_header(&mut headers, "authorization", &format!("{scheme} {access}"))?;
        } else {
            // Older NewAPI installations return a user ID and session cookies.
            p.user_id = text(&login.data, &["id", "user_id", "userId"])
                .ok_or_else(|| RemoteError::invalid("/api/user/login"))?;
            let cookies = login
                .headers
                .get_all("set-cookie")
                .iter()
                .filter_map(|v| v.to_str().ok())
                .filter_map(|v| v.split(';').next())
                .filter(|v| v.contains('='))
                .collect::<Vec<_>>()
                .join("; ");
            if cookies.is_empty() {
                return Err(RemoteError {
                    message: "站点登录未返回会话 Cookie，请检查账号或站点的二次验证要求".into(),
                    unauthorized: true,
                    ..RemoteError::default()
                });
            }
            insert_header(&mut headers, "cookie", &cookies)?;
            insert_header(&mut headers, "new-api-user", &p.user_id)?;
        }
    } else {
        let access = decrypt(s, &p.access_token)?;
        insert_header(&mut headers, "authorization", &format!("Bearer {access}"))?;
        if !access.starts_with("nap_") {
            insert_header(&mut headers, "new-api-user", &p.user_id)?;
        }
    }
    Ok(headers)
}

async fn fetch_new(s: &Shared, p: &mut Provider) -> Result<Metrics, RemoteError> {
    let headers = new_auth_headers(s, p).await?;
    let status = request(s, p, "/api/status", &HeaderMap::new(), None).await?;
    let unit = number(&status.data, &["quota_per_unit"])
        .filter(|v| *v > 0.0)
        .ok_or_else(|| RemoteError::invalid("/api/status"))?;
    let me = request(s, p, "/api/user/self", &headers, None).await?.data;
    if let Some(user_id) = text(&me, &["id", "user_id", "userId"])
        .filter(|id| id != "0" && id.len() <= 128 && !id.chars().any(char::is_control))
    {
        p.user_id = user_id;
    }
    // New API reports calendar days in China Standard Time, independent of the host timezone.
    let end = now() + 1;
    let start = (end - 1 + 8 * 3600).div_euclid(86400) * 86400 - 8 * 3600;
    let stat_path =
        format!("/api/log/self/stat?type=2&start_timestamp={start}&end_timestamp={end}");
    let stat = request(s, p, &stat_path, &headers, None).await.ok();
    let quota =
        number(&me, &["quota", "balance"]).ok_or_else(|| RemoteError::invalid("/api/user/self"))?;
    let used = number(&me, &["used_quota", "usedQuota", "used"]);
    let today = stat.and_then(|stat| number(&stat.data, &["quota", "used_quota", "usedQuota"]));
    Ok(Metrics {
        balance: Some(quota / unit),
        today_usage: today.map(|v| v / unit),
        total_usage: used.map(|v| v / unit),
        total_recharged: used.map(|v| (quota + v) / unit),
        total_recharged_estimated: used.is_some(),
        currency: usd(),
    })
}

async fn fetch(
    s: &Shared,
    p: &mut Provider,
    turnstile_token: Option<&str>,
) -> Result<Metrics, RemoteError> {
    if p.kind == "sub2api" {
        normalize_sub_token(s, p)?;
        let metrics = fetch_sub(s, p, turnstile_token).await?;
        routes::discover_gateway(s, p).await;
        Ok(metrics)
    } else {
        fetch_new(s, p).await
    }
}

pub(crate) fn same_connection(a: &Provider, b: &Provider) -> bool {
    a.base_url == b.base_url
        && a.gateway_url == b.gateway_url
        && a.model_gateway() == b.model_gateway()
        && a.kind == b.kind
        && a.auth_mode == b.auth_mode
        && a.username == b.username
        && a.user_id == b.user_id
        && a.password == b.password
        && a.access_token == b.access_token
        && a.refresh_token == b.refresh_token
        && a.token_type == b.token_type
}

fn connection_key(s: &Shared, p: &Provider) -> Result<String, RemoteError> {
    // Only this digest is used as the lookup key; cached credentials remain encrypted.
    let identity = json!({"kind":p.kind,"base_url":p.base_url,"auth_mode":p.auth_mode,
        "username":p.username,"user_id":if p.auth_mode == "token" {p.user_id.as_str()} else {""},
        "password":decrypt(s, &p.password)?,"access_token":decrypt(s, &p.access_token)?,
        "refresh_token":decrypt(s, &p.refresh_token)?,"token_type":p.token_type});
    Ok(crate::store::digest(&identity.to_string()))
}

fn cache_rotation(s: &Shared, before: &Provider, after: &Provider) -> Result<(), ApiError> {
    if before.access_token == after.access_token && before.refresh_token == after.refresh_token {
        return Ok(());
    }
    let mut cache = s
        .provider_preflights
        .lock()
        .map_err(|_| bad("服务商预检缓存不可用"))?;
    cache.retain(|_, (expires, _)| *expires > now());
    if cache.len() >= 256
        && !cache.contains_key(&before.preflight_key)
        && let Some(oldest) = cache
            .iter()
            .min_by_key(|(_, (expires, _))| *expires)
            .map(|(key, _)| key.clone())
    {
        cache.remove(&oldest);
    }
    cache.insert(before.preflight_key.clone(), (now() + 600, after.clone()));
    Ok(())
}

fn persist_result(
    s: &Shared,
    before: &Provider,
    after: &Provider,
    metrics: Option<Metrics>,
    error: Option<String>,
) -> Result<Provider, ApiError> {
    s.store
        .update(|c| {
            let current = c
                .providers
                .iter_mut()
                .find(|p| p.id == before.id)
                .ok_or("服务商已被删除")?;
            if !same_connection(current, before) {
                return Err("服务商认证配置已更改，请重新刷新".into());
            }
            current
                .advertised_gateway_url
                .clone_from(&after.advertised_gateway_url);
            current.authentication_failed = after.authentication_failed;
            current.update_bound_routes(before, &mut c.accounts);
            current.access_token = after.access_token.clone();
            current.refresh_token = after.refresh_token.clone();
            current.token_type = after.token_type.clone();
            current.user_id = after.user_id.clone();
            if let Some(metrics) = metrics {
                current.metrics = metrics;
                current.last_synced_at = Some(now());
            }
            current.status = if error.is_some() {
                "error"
            } else {
                "connected"
            }
            .into();
            current.last_error = error;
            current.updated_at = now();
            Ok(current.clone())
        })
        .map_err(|error| ApiError(StatusCode::CONFLICT, error))
}

async fn refresh_saved(s: &Shared, id: &str) -> Result<Provider, ApiError> {
    // Look up credentials after acquiring the gate: another operation may just have rotated them.
    let session = s.provider_sessions.lock(id).await;
    let before = lookup(s, id)?;
    require_authenticated(&before)?;
    verify_saved(s.clone(), before, None, session).await
}

// The verification owns the gate until the durable write completes, even if
// the HTTP client disconnects after a one-time credential has been redeemed.
async fn verify_saved(
    s: Shared,
    before: Provider,
    proof: Option<String>,
    session: tokio::sync::OwnedMutexGuard<()>,
) -> Result<Provider, ApiError> {
    tokio::spawn(async move {
        let _session = session;
        let mut after = before.clone();
        let result = fetch(&s, &mut after, proof.as_deref()).await;
        after.authentication_failed = result
            .as_ref()
            .is_err_and(|e| e.login_failed || e.unauthorized);
        match result {
            Ok(metrics) => persist_result(&s, &before, &after, Some(metrics), None),
            Err(error) => persist_result(&s, &before, &after, None, Some(error.message)),
        }
    })
    .await
    .map_err(|_| {
        ApiError(
            StatusCode::INTERNAL_SERVER_ERROR,
            "同步服务商失败，请刷新后查看".into(),
        )
    })?
}

pub async fn refresh(
    State(s): State<Shared>,
    h: HeaderMap,
    Path(provider_id): Path<String>,
) -> Result<Response, ApiError> {
    auth(&s, &h)?;
    let stored = refresh_saved(&s, &provider_id).await?;
    Ok(if let Some(error) = &stored.last_error {
        (
            StatusCode::BAD_GATEWAY,
            Json(json!({"error":error,"provider":public(&stored)})),
        )
            .into_response()
    } else {
        Json(public(&stored)).into_response()
    })
}

pub async fn test(
    State(s): State<Shared>,
    h: HeaderMap,
    Json(input): Json<Input>,
) -> ApiResult<Value> {
    auth(&s, &h)?;
    let turnstile_token =
        (!input.turnstile_token.trim().is_empty()).then(|| input.turnstile_token.clone());
    let _session = match &input.id {
        Some(id) => Some(s.provider_sessions.lock(id).await),
        None => None,
    };
    let existing = input
        .id
        .as_deref()
        .map(|provider_id| lookup(&s, provider_id))
        .transpose()?;
    let mut candidate = build(&s, input, existing.as_ref())?;
    normalize_sub_token(&s, &mut candidate).map_err(|e| bad(&e.message))?;
    let preview_rt = candidate.kind == "sub2api"
        && candidate.auth_mode == "token"
        && !candidate.refresh_token.is_empty();
    let needs_save = || {
        ApiError(
            StatusCode::CONFLICT,
            "预览不会使用一次性 Refresh Token，请保存并验证".into(),
        )
    };
    if preview_rt {
        if candidate.access_token.is_empty() {
            return Err(needs_save());
        }
        candidate.refresh_token.clear();
    }
    let before = candidate.clone();
    let result = fetch(&s, &mut candidate, turnstile_token.as_deref()).await;
    if candidate.auth_mode == "password" && candidate.kind == "sub2api" {
        cache_rotation(&s, &before, &candidate)?;
        if let Some(existing) = &existing
            && connection_key(&s, existing).ok().as_ref() == Some(&before.preflight_key)
            && (candidate.access_token != existing.access_token
                || candidate.refresh_token != existing.refresh_token)
        {
            // An edited gateway is only a preview. Persist only the password session.
            let mut rotated = existing.clone();
            rotated.access_token.clone_from(&candidate.access_token);
            rotated.refresh_token.clone_from(&candidate.refresh_token);
            rotated.token_type.clone_from(&candidate.token_type);
            persist_result(
                &s,
                existing,
                &rotated,
                result.as_ref().ok().cloned(),
                result.as_ref().err().map(|e| e.message.clone()),
            )?;
        }
    }
    let metrics = result.map_err(|e| {
        if preview_rt && e.can_relogin() {
            needs_save()
        } else {
            ApiError(StatusCode::BAD_GATEWAY, e.message)
        }
    })?;
    let mut out = json!(metrics);
    out["ok"] = json!(true);
    out["advertised_gateway_url"] = json!(candidate.advertised_gateway_url);
    out["endpoint"] = json!(candidate.model_gateway());
    out["user_id"] = json!(candidate.user_id);
    Ok(Json(out))
}

#[cfg(test)]
mod domain_migration_tests {
    use super::*;
    use crate::store::{Account, Config, ProviderBinding, Store};

    fn bound_account(endpoint: &str, provider_id: &str) -> Account {
        Account {
            name: "saved account".into(),
            endpoint: endpoint.into(),
            api_key: "encrypted-key".into(),
            provider_binding: Some(ProviderBinding {
                provider_id: provider_id.into(),
                key_id: "saved-key-id".into(),
                status: "active".into(),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn old_official_domains_and_bound_accounts_migrate_without_changing_other_fields() {
        for old in ["https://www.zayuapi.com", "https://zayuapi.com/"] {
            let mut provider = official_provider();
            provider.base_url = old.into();
            provider.password = "encrypted-password".into();
            provider.access_token = "encrypted-access-token".into();
            let mut config = Config::default();
            config.providers.push(provider);
            config
                .accounts
                .push(bound_account(old, OFFICIAL_PROVIDER_ID));
            config.accounts.push(bound_account(
                &format!("{}/v1/", old.trim_end_matches('/')),
                OFFICIAL_PROVIDER_ID,
            ));
            let mut expected = serde_json::to_value(&config).unwrap();
            expected["providers"][0]["base_url"] = json!(OFFICIAL_PROVIDER_URL);
            expected["accounts"][0]["endpoint"] = json!(OFFICIAL_PROVIDER_URL);
            expected["accounts"][1]["endpoint"] = json!(format!("{OFFICIAL_PROVIDER_URL}/v1"));
            migrate_official_domain(&mut config);
            assert_eq!(serde_json::to_value(&config).unwrap(), expected);
            migrate_official_domain(&mut config);
            assert_eq!(serde_json::to_value(&config).unwrap(), expected);
        }
    }

    #[test]
    fn custom_providers_manual_accounts_and_noncanonical_urls_are_not_rewritten() {
        let mut config = Config::default();
        for url in [
            "https://www.zayuapi.com.evil.invalid",
            "https://www.zayuapi.com/alternate",
            "https://www.zayuapi.com:444",
            "http://www.zayuapi.com",
            "https://www.zayuapi.com?x=1",
            OFFICIAL_PROVIDER_URL,
        ] {
            let mut provider = official_provider();
            provider.base_url = url.into();
            config.providers.push(provider);
            config
                .accounts
                .push(bound_account(url, OFFICIAL_PROVIDER_ID));
        }
        let mut custom = official_provider();
        custom.id = "custom-provider".into();
        custom.base_url = "https://www.zayuapi.com".into();
        config.providers.push(custom);
        config
            .accounts
            .push(bound_account("https://www.zayuapi.com", "custom-provider"));
        config.accounts.push(Account {
            endpoint: "https://www.zayuapi.com".into(),
            ..Default::default()
        });
        let expected = serde_json::to_value(&config).unwrap();
        migrate_official_domain(&mut config);
        assert_eq!(serde_json::to_value(&config).unwrap(), expected);
    }

    #[test]
    fn opening_existing_database_persists_domain_migration_and_preserves_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(dir.path()).unwrap();
        let encrypted = store.seal("domain-migration-test-secret").unwrap();
        store
            .update(|config| {
                let mut provider = official_provider();
                provider.base_url = "https://www.zayuapi.com".into();
                provider.password = encrypted.clone();
                config.providers.push(provider);
                let mut account = bound_account("https://www.zayuapi.com/v1", OFFICIAL_PROVIDER_ID);
                account.api_key = encrypted.clone();
                config.accounts.push(account);
                Ok(())
            })
            .unwrap();
        drop(store);
        let reopened = Store::open(dir.path()).unwrap();
        let config = reopened.config().unwrap();
        assert_eq!(config.providers[0].base_url, OFFICIAL_PROVIDER_URL);
        assert_eq!(
            config.accounts[0].endpoint,
            format!("{OFFICIAL_PROVIDER_URL}/v1")
        );
        assert_eq!(config.providers[0].password, encrypted);
        assert_eq!(config.accounts[0].api_key, encrypted);
        assert_eq!(
            reopened.unseal(&encrypted).unwrap(),
            "domain-migration-test-secret"
        );
        let db = rusqlite::Connection::open(dir.path().join("zako.db")).unwrap();
        let saved: String = db
            .query_row("SELECT value FROM config WHERE id=1", [], |r| r.get(0))
            .unwrap();
        assert!(!saved.contains("zayuapi.com"));
        assert!(!saved.contains("domain-migration-test-secret"));
        assert_eq!(
            serde_json::from_str::<Value>(&saved).unwrap(),
            serde_json::to_value(config).unwrap()
        );
    }
}
