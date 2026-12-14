import test from "node:test";
import assert from "node:assert/strict";
import { createdKey, normalizedSite, payload, providerOption, rate, refreshOnly } from "../src/providerProtocol.ts";

const form = { kind: "sub2api", auth_mode: "token", name: " Panel ", base_url: "https://panel.example/tenant/api/v1/", gateway_url: "https://models.example/v1", username: "user", password: "hidden", user_id: "13", access_token: " rt_example ", refresh_token: "", token_type: "Bearer", price_multiplier: "7", notes: "" };

test("mounted panels and refresh-only saves keep login secrets separated", () => {
  assert.equal(normalizedSite(form.base_url), "https://panel.example/tenant");
  assert.equal(normalizedSite(form.base_url, "newapi"), "https://panel.example/tenant/api/v1");
  assert.equal(refreshOnly(form), true);
  const data = payload(form);
  assert.equal(data.refresh_token, "rt_example");
  assert.equal(data.gateway_url, form.gateway_url);
  assert.equal(data.access_token, undefined);
  assert.equal(data.password, undefined);
  assert.equal(data.user_id, undefined);
  assert.equal(refreshOnly({ ...form, access_token: "session", refresh_token: "rt_1" }), false);
  const password = payload({ ...form, auth_mode: "password", kind: "newapi" });
  assert.equal(password.gateway_url, undefined);
  assert.equal(password.access_token, undefined);
  assert.equal(password.refresh_token, undefined);
  assert.equal(password.password, form.password);
});

test("only an authentication failure disables the provider picker", () => {
  for (const state of ["connected", "pending", "sync_failed", "not_authenticated"]) {
    assert.equal(providerOption({ ...form, state }).available, state !== "not_authenticated");
  }
  assert.equal(providerOption({ ...form, status: "not_authenticated" }).available, false);
  assert.equal(rate(0), "0×");
  assert.equal(rate(0.1234567), "0.1235×");
  assert.equal(rate(null), "—");
});

test("only an available, confirmed key ID is selected after creation", () => {
  const keys = ["8", "9", "10"].map((id) => ({ name: "same", id, available: id !== "9" }));
  assert.equal(createdKey(keys, "10"), keys[2]);
  for (const id of ["", "9", "11"]) assert.equal(createdKey(keys, id), undefined);
});
