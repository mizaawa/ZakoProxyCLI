//! Provider-owned API keys are resolved only by the backend; public results contain metadata.
use crate::{
    ApiError, ApiResult, Shared, bad,
    providers::{self, Provider, RemoteError},
    store::{Account, ProviderBinding, now},
};
use axum::{
    Json,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};

#[derive(Clone, Serialize)]
pub struct ProviderKey {
    pub id: String,
    pub name: String,
    pub group_id: String,
    pub group_platform: String,
    pub group_name: String,
    pub group_multiplier: Option<f64>,
    pub status: String,
    pub available: bool,
    #[serde(skip)]
    secret: String,
}

#[derive(Serialize)]
struct ProviderGroup {
    id: String,
    name: String,
    multiplier: Option<f64>,
    platform: String,
    description: String,
    key_name: String,
}

#[derive(Deserialize)]
pub struct CreateKeyInput {
    group_id: String,
}

pub(crate) struct ResolvedKey {
    pub endpoint: String,
    pub secret: String,
    pub binding: ProviderBinding,
    pub snapshot: Provider,
}

/// Missing fields preserve a saved binding. Explicit null/empty pairs detach it.
#[derive(Deserialize, Default)]
pub(crate) struct Selection {
    #[serde(default, deserialize_with = "explicit_field")]
    provider_id: Option<Option<String>>,
    #[serde(default, deserialize_with = "explicit_field")]
    provider_key_id: Option<Option<String>>,
}
fn explicit_field<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Option<String>>, D::Error> {
    Option::<String>::deserialize(d).map(Some)
}
pub(crate) enum Choice {
    Api { detached: bool },
    Provider { provider_id: String, key_id: String },
}
impl Selection {
    pub(crate) fn choose(&self, account: Option<&Account>) -> Result<Choice, ApiError> {
        match (&self.provider_id, &self.provider_key_id) {
            (None, None) => Ok(match account.and_then(|a| a.provider_binding.as_ref()) {
                Some(b) if b.status == "provider_changed" => {
                    return Err(bad("服务商站点或身份已更改，请重新选择 API 密钥"));
                }
                Some(b) => Choice::Provider {
                    provider_id: b.provider_id.clone(),
                    key_id: b.key_id.clone(),
                },
                None => Choice::Api { detached: false },
            }),
            (Some(p), Some(k)) => {
                let p = p.as_deref().unwrap_or_default().trim();
                let k = k.as_deref().unwrap_or_default().trim();
                if p.is_empty() && k.is_empty() {
                    return Ok(Choice::Api {
                        detached: account.is_some_and(|a| a.provider_binding.is_some()),
                    });
                }
                if p.is_empty() || k.is_empty() || p.len() > 128 || !valid_id(k) {
                    return Err(bad("请选择完整的服务商和 API 密钥"));
                }
                Ok(Choice::Provider {
                    provider_id: p.into(),
                    key_id: k.into(),
                })
            }
            _ => Err(bad("provider_id 和 provider_key_id 必须同时提供")),
        }
    }
}
fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}
fn remote(error: RemoteError) -> ApiError {
    ApiError(StatusCode::BAD_GATEWAY, error.message)
}

async fn renew_sub_session(s: &Shared, p: &mut Provider) -> Result<String, RemoteError> {
    if !p.refresh_token.is_empty() {
        match providers::sub_refresh(s, p).await {
            Ok(access) => return Ok(access),
            Err(error) if error.can_relogin() && p.auth_mode == "password" => {}
            Err(error) => return Err(error),
        }
    }
    if p.auth_mode == "password" {
        providers::sub_password_login(s, p, None).await
    } else {
        providers::sub_refresh(s, p).await
    }
}

async fn headers(s: &Shared, p: &mut Provider) -> Result<HeaderMap, RemoteError> {
    let mut h = HeaderMap::new();
    if p.kind == "sub2api" {
        providers::normalize_sub_token(s, p)?;
        let mut access = providers::decrypt(s, &p.access_token)?;
        if access.is_empty() {
            access = renew_sub_session(s, p).await?;
        }
        providers::insert_header(
            &mut h,
            "authorization",
            &format!("{} {access}", p.token_type),
        )?;
    } else {
        h = providers::new_auth_headers(s, p).await?;
    }
    Ok(h)
}

fn rows(data: &Value) -> Option<&Vec<Value>> {
    data.as_array().or_else(|| {
        ["items", "list", "records", "data", "keys", "groups"]
            .iter()
            .find_map(|k| data.get(*k).and_then(Value::as_array))
    })
}
fn multiplier(data: &Value) -> Option<f64> {
    data.as_f64()
        .or_else(|| data.as_str().and_then(|v| v.parse().ok()))
        .or_else(|| {
            providers::number(
                data,
                &[
                    "rate_multiplier",
                    "rateMultiplier",
                    "ratio",
                    "multiplier",
                    "rate",
                ],
            )
        })
        .filter(|v| (0.0..=1_000_000.0).contains(v))
}
fn label(value: &Value, fields: &[&str], limit: usize) -> String {
    let value = providers::text(value, fields).unwrap_or_default();
    let clean = value
        .split(|c: char| c.is_control() || c.is_whitespace())
        .filter(|s| !s.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    clean.chars().take(limit).collect()
}

fn key_name(kind: &str, group: &str) -> String {
    // New API limits raw UTF-8 bytes, Sub2API limits the HTML-escaped name.
    let mut name = String::from("[杂鱼]");
    let mut budget = if kind == "newapi" { 30 } else { 100 } - name.len();
    for c in group.trim().chars() {
        let cost = if kind == "newapi" {
            c.len_utf8()
        } else {
            match c {
                '&' | '\'' | '"' => 5,
                '<' | '>' => 4,
                _ => c.len_utf8(),
            }
        };
        if cost > budget {
            break;
        }
        budget -= cost;
        name.push(c);
    }
    name
}

fn new_groups(data: &Value) -> Result<Vec<ProviderGroup>, RemoteError> {
    let mut groups = Vec::new();
    let mut add = |id: &str, item: &Value| {
        if id.trim().is_empty() || id.len() > 128 || id.chars().any(char::is_control) {
            return;
        }
        groups.push(ProviderGroup {
            id: id.into(),
            name: id.into(),
            key_name: key_name("newapi", id),
            multiplier: multiplier(item),
            platform: String::new(),
            description: label(item, &["desc", "description"], 160),
        });
    };
    match data {
        Value::Object(map) => {
            for (id, detail) in map {
                add(id, detail);
            }
        }
        Value::Array(items) => {
            for item in items {
                if let Some(id) = item.as_str().or_else(|| item["name"].as_str()) {
                    add(id, item);
                }
            }
        }
        _ => return Err(RemoteError::invalid("可用分组")),
    }
    Ok(groups)
}

// Only the account's available groups may be offered for creation. Pricing
// can supply display rates, but must never introduce a new writable group.
async fn available_groups(
    s: &Shared,
    p: &Provider,
    h: &HeaderMap,
) -> Result<Vec<ProviderGroup>, RemoteError> {
    let mut groups = Vec::new();
    if p.kind == "sub2api" {
        let response = providers::request(s, p, "/api/v1/groups/available", h, None).await?;
        for item in rows(&response.data).ok_or_else(|| RemoteError::invalid("可用分组"))? {
            if providers::text(item, &["status"]).is_some_and(|v| v != "active") {
                continue;
            }
            let id = providers::text(item, &["id", "group_id", "groupId"])
                .filter(|s| s.parse::<i64>().is_ok_and(|v| v > 0))
                .ok_or_else(|| RemoteError::invalid("可用分组 ID"))?;
            let name = label(item, &["name"], 120);
            if name.is_empty() {
                return Err(RemoteError::invalid("可用分组名称"));
            }
            groups.push(ProviderGroup {
                id,
                key_name: key_name(&p.kind, &name),
                name,
                multiplier: multiplier(item),
                platform: label(item, &["platform"], 32),
                description: label(item, &["description"], 160),
            });
        }
    } else {
        let response = match providers::request(s, p, "/api/user/self/groups", h, None).await {
            Err(e) if e.status == Some(StatusCode::NOT_FOUND) => {
                providers::request(s, p, "/api/user/groups", h, None).await?
            }
            result => result?,
        };
        groups = new_groups(&response.data)?;
    }
    let mut ids = HashSet::new();
    if groups.iter().any(|group| !ids.insert(group.id.clone())) {
        return Err(RemoteError::invalid("可用分组 ID 重复"));
    }
    groups.sort_by(|a, b| a.id.cmp(&b.id));
    Ok(groups)
}

async fn rates(s: &Shared, p: &Provider, h: &HeaderMap) -> HashMap<String, f64> {
    let mut rates = HashMap::new();
    let sub = p.kind == "sub2api";
    let path = if sub {
        "/api/v1/groups/rates"
    } else {
        "/api/pricing"
    };
    let Ok(response) = providers::request(s, p, path, h, None).await else {
        return rates;
    };
    let data = if sub {
        &response.data
    } else {
        response
            .envelope
            .get("group_ratio")
            .unwrap_or(&response.data["group_ratio"])
    };
    if let Some(items) = rows(data) {
        for item in items {
            if let (Some(id), Some(rate)) = (
                providers::text(item, &["group_id", "groupId", "id"]),
                multiplier(item),
            ) {
                rates.insert(id, rate);
            }
        }
    } else if let Some(map) = data.as_object() {
        for (id, value) in map {
            if let Some(rate) = multiplier(value) {
                rates.insert(id.clone(), rate);
            }
        }
    }
    rates
}

async fn authenticated_groups(
    s: &Shared,
    p: &mut Provider,
) -> Result<(HeaderMap, Vec<ProviderGroup>), RemoteError> {
    let mut h = headers(s, p).await?;
    let mut groups = match available_groups(s, p, &h).await {
        Err(error)
            if error.can_relogin()
                && p.kind == "sub2api"
                && (!p.refresh_token.is_empty() || p.auth_mode == "password") =>
        {
            let access = renew_sub_session(s, p).await?;
            providers::insert_header(
                &mut h,
                "authorization",
                &format!("{} {access}", p.token_type),
            )?;
            available_groups(s, p, &h).await?
        }
        result => result?,
    };
    let rates = rates(s, p, &h).await;
    for group in &mut groups {
        group.multiplier = rates.get(&group.id).copied().or(group.multiplier);
    }
    Ok((h, groups))
}

fn key_metadata(
    p: &Provider,
    item: &Value,
    groups: &HashMap<String, ProviderGroup>,
    rates: &HashMap<String, f64>,
    default_group: &str,
) -> Result<ProviderKey, RemoteError> {
    let id = providers::text(item, &["id"])
        .filter(|v| valid_id(v))
        .ok_or_else(|| RemoteError::invalid("API 密钥 ID"))?;
    let raw = providers::text(item, &["status"])
        .unwrap_or_default()
        .to_lowercase();
    let mut status = match raw.as_str() {
        "1" | "enabled" | "active" | "normal" => "active".into(),
        "2" | "inactive" | "disabled" => "disabled".into(),
        "3" | "expired" => "expired".into(),
        "4" | "quota_exhausted" | "exhausted" => "quota_exhausted".into(),
        "" => "unknown".into(),
        _ => raw,
    };
    let expires = if p.kind == "newapi" {
        providers::number(item, &["expired_time"])
            .filter(|v| *v > 0.0)
            .map(|v| v as i64)
    } else {
        item.get("expires_at")
            .and_then(Value::as_str)
            .and_then(|v| chrono::DateTime::parse_from_rfc3339(v).ok())
            .map(|v| v.timestamp())
    };
    if status == "active" && expires.is_some_and(|v| v <= now()) {
        status = "expired".into();
    }
    let exhausted = if p.kind == "sub2api" {
        providers::number(item, &["quota"])
            .filter(|v| *v > 0.0)
            .zip(providers::number(item, &["quota_used"]))
            .is_some_and(|(quota, used)| used >= quota)
    } else {
        item.get("unlimited_quota").and_then(Value::as_bool) != Some(true)
            && providers::number(item, &["remain_quota"]).is_some_and(|v| v <= 0.0)
    };
    if status == "active" && exhausted {
        status = "quota_exhausted".into();
    }
    let group_id = if p.kind == "sub2api" {
        providers::text(item, &["group_id", "groupId"])
            .or_else(|| providers::text(&item["group"], &["id"]))
    } else {
        providers::text(item, &["group"])
    }
    .unwrap_or_default();
    let effective_id = if group_id.is_empty() {
        default_group
    } else {
        &group_id
    };
    let group = groups.get(effective_id);
    let group_name = providers::text(&item["group"], &["name"])
        .or_else(|| group.map(|g| g.name.clone()))
        .unwrap_or_else(|| effective_id.to_owned());
    let group_platform = providers::text(&item["group"], &["platform"])
        .or_else(|| group.map(|g| g.platform.clone()))
        .unwrap_or_default();
    let group_multiplier = rates
        .get(effective_id)
        .copied()
        .or_else(|| multiplier(&item["group"]))
        .or_else(|| group.and_then(|g| g.multiplier));
    let name = label(item, &["name"], 120);
    let name = if p.kind == "sub2api" {
        name.replace("&lt;", "<")
            .replace("&gt;", ">")
            .replace("&#34;", "\"")
            .replace("&#39;", "'")
            .replace("&amp;", "&")
    } else {
        name
    };
    Ok(ProviderKey {
        id,
        name,
        group_name,
        group_platform,
        group_id,
        group_multiplier,
        available: status == "active",
        status,
        secret: providers::text(item, &["key", "token", "api_key"]).unwrap_or_default(),
    })
}

async fn key_rows(
    s: &Shared,
    p: &Provider,
    h: &HeaderMap,
    selected: Option<&str>,
) -> Result<Vec<Value>, RemoteError> {
    let new_api = p.kind == "newapi";
    if new_api && let Some(id) = selected {
        match providers::request(s, p, &format!("/api/token/{id}"), h, None).await {
            Ok(row) if providers::text(&row.data, &["id"]).as_deref() == Some(id) => {
                return Ok(vec![row.data]);
            }
            Ok(row) if row.data.get("id").is_some() => {
                return Err(RemoteError::invalid("API 密钥 ID 不匹配"));
            }
            Err(e)
                if !e.status.is_some_and(|v| {
                    v.is_server_error()
                        || matches!(v, StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED)
                }) =>
            {
                return Err(e);
            }
            _ => {} // Legacy installations have no detail endpoint.
        }
    }
    let mut items = Vec::new();
    let mut ids = HashSet::new();
    let mut page = 1;
    for request_no in 0..=50 {
        let path = if new_api {
            format!("/api/token/?p={page}&page_size=100")
        } else {
            format!("/api/v1/keys?page={page}&page_size=100&sort_by=created_at&sort_order=desc")
        };
        let response = providers::request(s, p, &path, h, None).await?;
        let data = &response.data;
        if new_api && request_no == 0 && (data.is_array() || data.is_null()) {
            // Bare lists use zero-based page numbers on older New API sites.
            page = 0;
            continue;
        }
        let total = providers::number(data, &["total", "count"])
            .or_else(|| providers::number(&response.envelope, &["total", "count"]))
            .filter(|n| *n >= 0.0);
        if data.is_null()
            || ["items", "list", "records", "data"]
                .iter()
                .any(|k| data.get(*k).is_some_and(Value::is_null))
        {
            return Ok(items);
        }
        let page_items = rows(data).ok_or_else(|| RemoteError::invalid("API 密钥列表"))?;
        let previous = ids.len();
        for item in page_items {
            let id = providers::text(item, &["id"])
                .filter(|v| valid_id(v))
                .ok_or_else(|| RemoteError::invalid("API 密钥 ID"))?;
            if selected == Some(&id) {
                return Ok(vec![item.clone()]);
            }
            if ids.insert(id) && selected.is_none() {
                items.push(item.clone());
            }
            if ids.len() > 10000 {
                return Err(RemoteError::invalid("API 密钥列表超过10000条"));
            }
        }
        // A capped page can be shorter than requested even with more results.
        if ids.len() == previous || total.is_some_and(|n| ids.len() as f64 >= n) {
            return Ok(items);
        }
        page += 1;
    }
    Err(RemoteError::invalid("API 密钥列表分页过多"))
}

async fn read_keys(
    s: &Shared,
    p: &Provider,
    h: &HeaderMap,
    selected: Option<&str>,
) -> Result<Vec<ProviderKey>, RemoteError> {
    let items = key_rows(s, p, h, selected).await?;
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let enrich = async {
        let groups = available_groups(s, p, h)
            .await
            .unwrap_or_default()
            .into_iter()
            .map(|g| (g.id.clone(), g))
            .collect::<HashMap<_, _>>();
        let rates = rates(s, p, h).await;
        let default_group = if p.kind == "newapi"
            && items
                .iter()
                .any(|v| providers::text(v, &["group"]).is_none())
        {
            providers::request(s, p, "/api/user/self", h, None)
                .await
                .ok()
                .and_then(|r| providers::text(&r.data, &["group"]))
                .unwrap_or_default()
        } else {
            String::new()
        };
        (groups, rates, default_group)
    };
    let (groups, rates, default_group) =
        tokio::time::timeout(std::time::Duration::from_secs(3), enrich)
            .await
            .unwrap_or_default();
    items
        .iter()
        .map(|item| key_metadata(p, item, &groups, &rates, &default_group))
        .collect()
}

fn complete_secret(secret: &str) -> bool {
    !secret.is_empty()
        && secret.len() <= 4096
        && !secret.contains('*')
        && !secret.contains("...")
        && secret.bytes().all(|b| b.is_ascii_graphic())
}

fn gateway_failure(error: &RemoteError) -> bool {
    error
        .status
        .is_some_and(|s| matches!(s.as_u16(),502..=504|520..=524))
}

async fn new_key_secret(
    s: &Shared,
    p: &Provider,
    h: &HeaderMap,
    id: &str,
) -> Result<String, RemoteError> {
    let path = format!("/api/token/{id}/key");
    let mut response = providers::request(s, p, &path, h, Some(json!({}))).await;
    if response.as_ref().is_err_and(gateway_failure) {
        // Reveal is read-only. Never apply this retry to creation or to permission errors.
        response = providers::request(s, p, &path, h, Some(json!({}))).await;
        if response.as_ref().is_err_and(gateway_failure)
            && let Ok(value) = id.parse::<i64>()
            && value > 0
        {
            let batch = providers::request(
                s,
                p,
                "/api/token/batch/keys",
                h,
                Some(json!({"ids":[value]})),
            )
            .await?;
            return batch.data["keys"][id]
                .as_str()
                .map(str::to_owned)
                .ok_or_else(|| RemoteError::invalid("完整 API 密钥"));
        }
    }
    let result = match response {
        Err(e)
            if matches!(
                e.status,
                Some(StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED)
            ) =>
        {
            providers::request(s, p, &path, h, None).await?
        }
        result => result?,
    };
    result
        .data
        .as_str()
        .map(str::to_owned)
        .or_else(|| providers::text(&result.data, &["key", "token", "api_key"]))
        .ok_or_else(|| RemoteError::invalid("完整 API 密钥"))
}

fn persist_auth(s: &Shared, before: &Provider, after: &Provider) -> Result<(), ApiError> {
    s.store.update(|c| {
        let stored = c
            .providers
            .iter_mut()
            .find(|v| v.id == before.id)
            .ok_or("服务商已删除，请重新选择")?;
        if !providers::same_connection(stored, before) {
            return Err("服务商登录信息已更改，请重新操作".into());
        }
        stored.access_token = after.access_token.clone();
        stored.refresh_token = after.refresh_token.clone();
        stored.token_type = after.token_type.clone();
        stored.user_id = after.user_id.clone();
        Ok(())
    })?;
    Ok(())
}
/// Only Sub2API sessions that can rotate credentials need an exclusive lease.
/// Static-token key reads must stay concurrent so a slow fetch cannot block a key switch or revocation.
async fn key_session(
    s: &Shared,
    id: &str,
) -> Result<(Provider, Option<tokio::sync::OwnedMutexGuard<()>>), ApiError> {
    let provider = providers::lookup(s, id)?;
    if provider.kind == "sub2api"
        && (provider.auth_mode == "password"
            || !provider.refresh_token.is_empty()
            || providers::decrypt(s, &provider.access_token)
                .map_err(remote)?
                .starts_with("rt_"))
    {
        let guard = s.provider_sessions.lock(id).await;
        let current = providers::lookup(s, id)?;
        if current.kind != provider.kind
            || current.base_url != provider.base_url
            || current.auth_mode != provider.auth_mode
            || current.username != provider.username
            || current.model_gateway() != provider.model_gateway()
        {
            return Err(bad("站点或网关已更改，请刷新服务商后重新选择"));
        }
        Ok((current, Some(guard)))
    } else {
        Ok((provider, None))
    }
}

async fn load(
    s: &Shared,
    provider_id: &str,
    selected: Option<&str>,
) -> Result<(Provider, Vec<ProviderKey>), ApiError> {
    let (before, _session) = key_session(s, provider_id).await?;
    providers::require_authenticated(&before)?;
    let mut p = before.clone();
    let result = async {
        let mut h = headers(s, &mut p).await?;
        let mut keys = match read_keys(s, &p, &h, selected).await {
            Err(e)
                if e.can_relogin()
                    && p.kind == "sub2api"
                    && (!p.refresh_token.is_empty() || p.auth_mode == "password") =>
            {
                let access = renew_sub_session(s, &mut p).await?;
                providers::insert_header(
                    &mut h,
                    "authorization",
                    &format!("{} {access}", p.token_type),
                )?;
                read_keys(s, &p, &h, selected).await?
            }
            result => result?,
        };
        if let Some(id) = selected
            && let Some(key) = keys.iter_mut().find(|v| v.id == id && v.available)
        {
            if p.kind == "newapi" {
                if !complete_secret(&key.secret) {
                    key.secret = new_key_secret(s, &p, &h, id).await?;
                }
                if complete_secret(&key.secret) && !key.secret.starts_with("sk-") {
                    key.secret.insert_str(0, "sk-");
                }
            }
            if !complete_secret(&key.secret) {
                return Err(RemoteError::invalid("完整 API 密钥"));
            }
        }
        Ok(keys)
    }
    .await;
    // A successful token rotation must survive even if the subsequent key request fails.
    persist_auth(s, &before, &p)?;
    Ok((p, result.map_err(remote)?))
}

pub async fn list(
    State(s): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    crate::api::auth(&s, &h)?;
    let (p, keys) = load(&s, &id, None).await?;
    Ok(Json(
        json!({"provider_id":p.id,"site_type":p.kind,"endpoint":p.model_gateway(),"keys":keys,"synced_at":now()}),
    ))
}

pub async fn groups(
    State(s): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    crate::api::auth(&s, &h)?;
    let (before, _session) = key_session(&s, &id).await?;
    providers::require_authenticated(&before)?;
    let mut provider = before.clone();
    let result = authenticated_groups(&s, &mut provider).await;
    persist_auth(&s, &before, &provider)?;
    let (_, groups) = result.map_err(remote)?;
    Ok(Json(
        json!({"provider_id":id,"site_type":provider.kind,"groups":groups}),
    ))
}

pub async fn create(
    State(s): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
    Json(input): Json<CreateKeyInput>,
) -> ApiResult<Value> {
    crate::api::auth(&s, &h)?;
    let (before, _session) = key_session(&s, &id).await?;
    providers::require_authenticated(&before)?;
    if input.group_id.is_empty() || input.group_id.len() > 256 {
        return Err(bad("请选择有效的上游分组"));
    }
    let mut provider = before.clone();
    let result = authenticated_groups(&s, &mut provider).await;
    // Persist any single-use refresh rotation before the mutation. A later
    // local error must not report a successful key creation as retryable.
    persist_auth(&s, &before, &provider)?;
    let (mut headers, groups) = result.map_err(remote)?;
    let group = groups
        .iter()
        .find(|group| group.id == input.group_id)
        .ok_or_else(|| bad("该分组已不可用，请刷新后重新选择"))?;
    let name = &group.key_name;
    let mut known = HashSet::new();
    if provider.kind == "newapi" {
        for row in key_rows(&s, &provider, &headers, None)
            .await
            .map_err(remote)?
        {
            if let Some(id) = providers::text(&row, &["id"]) {
                known.insert(id);
            }
        }
    } else {
        providers::insert_header(
            &mut headers,
            "idempotency-key",
            &format!("provider-key-{}", uuid::Uuid::new_v4()),
        )
        .map_err(remote)?;
    }
    let (path, body) = if provider.kind == "sub2api" {
        (
            "/api/v1/keys",
            json!({"name":name,"group_id":group.id.parse::<u64>().map_err(|_| bad("无效的上游分组 ID"))?}),
        )
    } else {
        (
            "/api/token/",
            json!({"name":name,"group":group.id,"remain_quota":0,"unlimited_quota":true,"expired_time":-1,
            "model_limits_enabled":false,"model_limits":"","allow_ips":"","cross_group_retry":false}),
        )
    };
    // Never retry a creation POST, even after an authentication or transport
    // failure: the upstream may already have committed it.
    let created = providers::request(&s, &provider, path, &headers, Some(body))
        .await
        .map_err(|error| {
            if error
                .status
                .is_some_and(|s| s.is_client_error() || s.is_success())
            {
                return ApiError(StatusCode::UNPROCESSABLE_ENTITY, error.message);
            }
            ApiError(
                StatusCode::BAD_GATEWAY,
                format!(
                    "{}；请先刷新密钥列表确认结果，再决定是否重试",
                    error.message
                ),
            )
        })?;
    let mut key_id = providers::text(&created.data, &["id"]).filter(|v| valid_id(v));
    if key_id.is_none()
        && provider.kind == "newapi"
        && let Ok(after) = key_rows(&s, &provider, &headers, None).await
    {
        let mut matching = after
            .iter()
            .filter(|r| {
                r["name"] == name.as_str()
                    && providers::text(r, &["group"]).is_none_or(|v| v == group.id)
            })
            .filter_map(|r| providers::text(r, &["id"]))
            .filter(|id| !known.contains(id));
        key_id = matching.next();
        if matching.next().is_some() {
            // Two concurrent creations with the same name cannot be attributed safely.
            key_id = None;
        }
    }
    Ok(Json(
        json!({"provider_id":id,"created":true,"name":name,"group_id":group.id,"key_id":key_id.unwrap_or_default()}),
    ))
}
pub(crate) async fn resolve(
    s: &Shared,
    provider_id: &str,
    key_id: &str,
) -> Result<ResolvedKey, ApiError> {
    if !valid_id(key_id) {
        return Err(bad("无效的服务商 API 密钥 ID"));
    }
    let (p, keys) = load(s, provider_id, Some(key_id)).await?;
    let key = keys
        .into_iter()
        .find(|v| v.id == key_id)
        .ok_or_else(|| bad("服务商 API 密钥已删除或不存在，请重新选择"))?;
    if !key.available {
        return Err(bad("服务商 API 密钥已禁用、过期或额度耗尽，请重新选择"));
    }
    Ok(ResolvedKey {
        snapshot: p.clone(),
        endpoint: p.model_gateway().to_owned(),
        secret: key.secret,
        binding: ProviderBinding {
            provider_id: p.id,
            provider_name: p.name,
            site_type: p.kind,
            group_id: key.group_id,
            group_platform: key.group_platform,
            key_id: key.id,
            key_name: key.name,
            group_name: key.group_name,
            group_multiplier: key.group_multiplier,
            status: key.status,
            last_synced_at: now(),
        },
    })
}

pub(crate) async fn connection(
    s: &Shared,
    selection: &Selection,
    account: Option<&Account>,
    endpoint: &str,
    api_key: &str,
) -> Result<(String, String), ApiError> {
    match selection.choose(account)? {
        Choice::Provider {
            provider_id,
            key_id,
        } => {
            if !api_key.is_empty() {
                return Err(bad("服务商绑定模式不能提交手填 API 密钥"));
            }
            let resolved = resolve(s, &provider_id, &key_id).await?;
            Ok((resolved.endpoint, resolved.secret))
        }
        Choice::Api { detached } => {
            if detached && api_key.is_empty() {
                return Err(bad("解除服务商绑定后必须填写新的 API 密钥"));
            }
            let key = if api_key.is_empty() {
                account
                    .map(|a| s.store.unseal(&a.api_key))
                    .transpose()?
                    .unwrap_or_default()
            } else {
                api_key.into()
            };
            let endpoint = if endpoint.is_empty() {
                account.map(|a| a.endpoint.as_str()).unwrap_or_default()
            } else {
                endpoint
            };
            Ok((endpoint.into(), key))
        }
    }
}

pub async fn refresh_binding(
    State(s): State<Shared>,
    h: HeaderMap,
    Path(id): Path<String>,
) -> ApiResult<Value> {
    crate::api::auth(&s, &h)?;
    let mut account = s
        .store
        .config()?
        .accounts
        .into_iter()
        .find(|a| a.id == id)
        .ok_or_else(|| ApiError(StatusCode::NOT_FOUND, "Account not found".into()))?;
    let Some(mut binding) = account.provider_binding.clone() else {
        return Ok(Json(
            json!({"account_id":id,"endpoint":account.endpoint,"provider_binding":null,"available":false,"synced_at":now()}),
        ));
    };
    let before = binding.clone();
    let expected_secret = account.api_key.clone();
    let mut provider_snapshot = None;
    let mut available = false;
    match providers::lookup(&s, &binding.provider_id) {
        Err(ApiError(StatusCode::NOT_FOUND, _)) => {
            binding.status = "provider_missing".into();
            account.api_key.clear();
        }
        Err(e) => return Err(e),
        Ok(_) if binding.status == "provider_changed" => {
            // IDs are scoped to an upstream identity. Require an explicit new
            // selection instead of resolving the same ID on a different site.
            return Ok(Json(json!({
                "account_id":id,"endpoint":account.endpoint,"provider_binding":binding,
                "available":false,"synced_at":binding.last_synced_at
            })));
        }
        Ok(_) => {
            let (p, keys) = load(&s, &binding.provider_id, Some(&binding.key_id)).await?;
            provider_snapshot = Some(p.clone());
            account.endpoint = p.model_gateway().to_owned();
            binding.provider_name = p.name;
            binding.site_type = p.kind;
            if let Some(key) = keys.into_iter().find(|k| k.id == binding.key_id) {
                binding.key_name = key.name;
                binding.group_id = key.group_id;
                binding.group_platform = key.group_platform;
                binding.group_name = key.group_name;
                binding.group_multiplier = key.group_multiplier;
                binding.status = key.status;
                available = key.available;
                account.api_key = if available {
                    s.store.seal(&key.secret)?
                } else {
                    String::new()
                };
            } else {
                binding.status = "missing".into();
                account.api_key.clear();
            }
        }
    }
    binding.last_synced_at = now();
    account.provider_binding = Some(binding.clone());
    s.store.update(|c| {
        let current_provider = c.providers.iter().find(|p| p.id == before.provider_id);
        match (&provider_snapshot, current_provider) {
            (Some(snapshot), Some(current)) if providers::same_connection(snapshot, current) => {}
            (None, None) => {}
            _ => return Err("服务商已删除或登录信息已更改，请重新打开编辑".into()),
        }
        let stored = c
            .accounts
            .iter_mut()
            .find(|a| a.id == id)
            .ok_or("Account not found")?;
        if !stored.provider_binding.as_ref().is_some_and(|b| {
            b.provider_id == before.provider_id
                && b.key_id == before.key_id
                && b.status == before.status
                && b.last_synced_at == before.last_synced_at
        }) || stored.api_key != expected_secret
        {
            return Err("账号绑定已更改，请重新打开编辑".into());
        }
        stored.endpoint = account.endpoint.clone();
        stored.api_key = account.api_key.clone();
        stored.provider_binding = account.provider_binding.clone();
        Ok(())
    })?;
    s.proxy_clients.lock().unwrap().remove(&id);
    Ok(Json(
        json!({"account_id":id,"endpoint":account.endpoint,"provider_binding":binding,"available":available,"synced_at":binding.last_synced_at}),
    ))
}
