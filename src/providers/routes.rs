//! Dashboard requests and model traffic have separate roots. Never send a
//! dashboard credential to a gateway, or trust a foreign advertised origin.
use super::{Provider, RemoteError, request};
use crate::{ApiError, Shared, bad, store::Account};
use axum::http::{HeaderMap, StatusCode};
use std::time::Duration;

pub(super) fn mount(raw: &str, suffixes: &[&str]) -> Result<String, ApiError> {
    let raw = raw.trim();
    let invalid = || bad("请使用 HTTP(S) 站点地址和普通路径，不要包含凭据、转义、查询参数或片段");
    // Validate before URL parsing can normalize away a dot segment.
    let (_, rest) = raw.split_once("://").ok_or_else(invalid)?;
    let (host, path) = rest.split_once('/').unwrap_or((rest, ""));
    if raw.len() > 2048
        || host.is_empty()
        || raw.contains(['%', '?', '#', '\\', '@'])
        || raw.chars().any(|c| c.is_whitespace() || c.is_control())
        || path.starts_with('/')
        || path.contains("//")
        || path.split('/').any(|part| {
            matches!(part, "." | "..")
                || !part
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"-._~".contains(&b))
        })
    {
        return Err(invalid());
    }
    let url = reqwest::Url::parse(raw).map_err(|_| invalid())?;
    if !matches!(url.scheme(), "http" | "https") || url.host_str().is_none() {
        return Err(invalid());
    }
    let root = url.as_str().trim_end_matches('/');
    Ok(suffixes
        .iter()
        .find_map(|s| root.strip_suffix(s))
        .unwrap_or(root)
        .to_owned())
}

pub(super) fn panel(raw: &str, kind: &str) -> Result<String, ApiError> {
    mount(raw, if kind == "sub2api" { &["/api/v1"] } else { &[] })
}

pub(super) fn gateway(raw: &str) -> Result<String, ApiError> {
    mount(raw, &["/v1", "/v1beta"])
}

impl Provider {
    pub(crate) fn model_gateway(&self) -> &str {
        if self.kind == "sub2api" {
            if !self.gateway_url.is_empty() {
                return &self.gateway_url;
            }
            if self
                .advertised_gateway_url
                .strip_prefix(&self.base_url)
                .is_some_and(|suffix| suffix.is_empty() || suffix.starts_with('/'))
            {
                return &self.advertised_gateway_url;
            }
        }
        &self.base_url
    }

    pub(super) fn update_bound_routes(&self, previous: &Provider, accounts: &mut [Account]) {
        if self.model_gateway() == previous.model_gateway() {
            return;
        }
        for account in accounts {
            if account
                .provider_binding
                .as_ref()
                .is_some_and(|b| b.provider_id == self.id && b.status == "active")
            {
                account.endpoint = self.model_gateway().to_owned();
            }
        }
    }
}

pub(super) async fn public_settings(
    s: &Shared,
    p: &Provider,
) -> Result<serde_json::Value, RemoteError> {
    match request(s, p, "/api/v1/settings/public", &HeaderMap::new(), None).await {
        Ok(response) if response.data.is_object() => Ok(response.data),
        Ok(_) => Err(RemoteError::invalid("/api/v1/settings/public")),
        Err(err)
            if matches!(
                err.status,
                Some(StatusCode::NOT_FOUND | StatusCode::METHOD_NOT_ALLOWED)
            ) =>
        {
            Ok(serde_json::json!({}))
        }
        Err(err) => Err(err),
    }
}

pub(super) async fn discover_gateway(s: &Shared, p: &mut Provider) {
    if p.gateway_url.is_empty()
        && let Ok(Ok(settings)) =
            tokio::time::timeout(Duration::from_secs(2), public_settings(s, p)).await
    {
        p.advertised_gateway_url = settings["api_base_url"]
            .as_str()
            .and_then(|v| gateway(v).ok())
            .unwrap_or_default();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_once_and_do_not_authorize_sibling_mounts_or_hosts() {
        let mut p = super::super::official_provider();
        p.base_url = panel("https://panel.example/org/api/v1/", "sub2api").unwrap();
        assert_eq!(p.base_url, "https://panel.example/org");
        for raw in [
            "https://panel.example/org2",
            "https://panel.example/other",
            "https://foreign.example/org",
        ] {
            p.advertised_gateway_url = raw.into();
            assert_eq!(p.model_gateway(), p.base_url);
        }
        p.advertised_gateway_url = gateway("https://panel.example/org/relay/v1beta/").unwrap();
        assert_eq!(p.model_gateway(), "https://panel.example/org/relay");
        p.gateway_url = gateway("https://explicit.example/api/v1").unwrap();
        assert_eq!(p.model_gateway(), "https://explicit.example/api");
        for invalid in ["a/../b", "./b", "a//b", "a%2fb", "a?x", "a#token", r"a\b"] {
            assert!(gateway(&format!("https://panel.example/{invalid}")).is_err());
        }
    }
}
