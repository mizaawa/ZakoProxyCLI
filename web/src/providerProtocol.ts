import type { ProviderAccountKey, ProviderSummary } from "./api";

export type ProviderFormValues = {
  name: string; kind: "sub2api" | "newapi"; base_url: string; gateway_url: string;
  auth_mode: "password" | "token"; username: string; password: string;
  access_token: string; refresh_token: string; user_id: string;
  token_type: string; price_multiplier: string; notes: string;
};

export function normalizedSite(value: string, kind: ProviderFormValues["kind"] = "sub2api") {
  try {
    const url = new URL(value.trim());
    const base = url.toString().replace(/\/+$/, "");
    return kind === "sub2api" ? base.replace(/\/api\/v1$/, "") : base;
  } catch { return ""; }
}

export function refreshOnly(values: ProviderFormValues) {
  if (values.kind !== "sub2api" || values.auth_mode !== "token") return false;
  const access = values.access_token.trim();
  return access.startsWith("rt_") || (!access && Boolean(values.refresh_token.trim()));
}

// Don't submit credentials from hidden fields when the platform or mode changes.
export function payload(values: ProviderFormValues, id?: string) {
  const sub = values.kind === "sub2api";
  const token = values.auth_mode === "token";
  const access = token ? values.access_token.trim() : "";
  const misplaced = sub && access.startsWith("rt_");
  return {
    id, name: values.name.trim(), kind: values.kind, base_url: values.base_url.trim(),
    gateway_url: sub ? values.gateway_url.trim() : undefined,
    auth_mode: values.auth_mode, username: token ? undefined : values.username.trim(),
    password: token ? undefined : values.password,
    user_id: !sub && token ? values.user_id.trim() : undefined,
    access_token: token && !misplaced ? access : undefined,
    refresh_token: sub && token ? values.refresh_token.trim() || (misplaced ? access : "") : undefined,
    token_type: sub && token ? values.token_type.trim() || "Bearer" : undefined,
    price_multiplier: Number(values.price_multiplier), notes: values.notes.trim(),
  };
}

export function rate(value: number | null) {
  return value == null || !Number.isFinite(value) ? "—" : `${Number(value.toFixed(4))}×`;
}

export function importState(provider: ProviderSummary) {
  return provider.state ?? (provider.status === "connected" ? "connected" : provider.status === "not_authenticated" ? "not_authenticated" : provider.status === "error" ? "sync_failed" : "pending");
}

export function providerOption(provider: ProviderSummary) {
  const state = importState(provider);
  const available = state !== "not_authenticated";
  const status = { connected: "已连接", pending: "待同步", sync_failed: "同步失败", not_authenticated: "未登录" }[state];
  const platform = provider.official ? "官方" : provider.kind === "sub2api" ? "Sub2API" : "New API";
  return { id: provider.id, name: provider.name, available, badge: `${platform} · ${status}`,
    detail: available ? provider.base_url : "请先在服务提供商中重新登录" };
}

export function createdKey(keys: ProviderAccountKey[], id: string) {
  return id ? keys.find((key) => key.id === id && key.available) : undefined;
}
