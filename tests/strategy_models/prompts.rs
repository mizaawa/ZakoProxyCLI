use super::*;
use axum::{Json, Router, http::Uri, response::IntoResponse, routing::post};
use rusqlite::Connection;

async fn create(state: &Shared, cookie: &str, extra: Value) -> (String, String) {
    let mut input = json!({"name":"original","group_id":"main"});
    input
        .as_object_mut()
        .unwrap()
        .extend(extra.as_object().unwrap().clone());
    let created = ok(state, "POST", "/api/keys", input, cookie).await;
    (
        format!("/api/keys/{}", created["id"].as_str().unwrap()),
        created["key"].as_str().unwrap().into(),
    )
}

#[tokio::test]
async fn all_builtin_details_match_the_full_catalog_without_truncation() {
    let (_dir, state, cookie) = fixture().await;
    let full = ok(&state, "GET", "/api/profiles", Value::Null, &cookie).await;
    let summary = ok(
        &state,
        "GET",
        "/api/profiles?summary=true",
        Value::Null,
        &cookie,
    )
    .await;
    let profiles = full.as_array().unwrap();
    assert_eq!(profiles.len(), profiles::all().len());
    assert_eq!(profiles.len(), summary.as_array().unwrap().len());
    for (item, brief) in profiles.iter().zip(summary.as_array().unwrap()) {
        assert!(brief.get("instruction").is_none());
        assert_eq!(brief["id"], item["id"]);
        let id = item["id"].as_str().unwrap();
        let path = format!("/api/profiles/{id}");
        let detail = ok(&state, "GET", &path, Value::Null, &cookie).await;
        assert!(&detail == item, "detail changed for {id}");
        assert!(!detail["instruction"].as_str().unwrap().trim().is_empty());
    }
    assert_eq!(
        request(&state, "GET", "/api/profiles/missing", Value::Null, "")
            .await
            .0,
        StatusCode::UNAUTHORIZED
    );
    assert_eq!(
        request(&state, "GET", "/api/profiles/missing", Value::Null, &cookie)
            .await
            .0,
        StatusCode::NOT_FOUND
    );
}

#[tokio::test]
async fn drafts_are_private_versioned_atomic_and_deleted_with_the_key() {
    let (dir, state, cookie) = fixture().await;
    let (key, _) = create(
        &state,
        &cookie,
        json!({"custom_instruction":"  private draft\n","custom_instruction_enabled":false,
        "custom_presets":[{"name":" first ","content":"standby only"}]}),
    )
    .await;
    let path = format!("{key}/prompts");
    assert_eq!(
        request(&state, "GET", &path, Value::Null, "").await.0,
        StatusCode::UNAUTHORIZED
    );
    for url in ["/api/keys", "/api/keys?usage=false"] {
        let list = ok(&state, "GET", url, Value::Null, &cookie).await;
        assert_eq!(list[0]["custom_instruction_enabled"], false);
        assert_eq!(list[0]["custom_preset_count"], 1);
        assert!(
            list[0].get("custom_presets").is_none() && list[0].get("custom_instruction").is_none()
        );
    }
    let db = Connection::open(dir.path().join("zako.db")).unwrap();
    let raw: String = db
        .query_row("SELECT value FROM config", [], |r| r.get(0))
        .unwrap();
    assert!(!raw.contains("custom_instruction") && !raw.contains("custom_presets"));
    let (body, library): (String, String) = db
        .query_row(
            "SELECT instruction,payload FROM key_prompts JOIN key_presets USING(key_id)",
            [],
            |r| Ok((r.get(0)?, r.get(1)?)),
        )
        .unwrap();
    assert!(!body.contains("private draft") && !library.contains("standby only"));
    ok(
        &state,
        "PUT",
        &key,
        json!({"name":"rename only","group_id":"main"}),
        &cookie,
    )
    .await;
    drop(state);
    let state = new_app(dir.path(), dir.path().join("web")).unwrap();
    let v = ok(&state, "GET", &path, Value::Null, &cookie).await;
    assert_eq!(v["custom_instruction"], "  private draft\n");
    assert_eq!(v["custom_presets"][0]["name"], "first");
    assert_eq!(v["prompt_revision"], 1);
    ok(&state,"PUT",&key,json!({"name":"enabled","group_id":"main","custom_instruction_enabled":true,"prompt_revision":1}),&cookie).await;
    let status = request(
        &state,
        "PUT",
        &key,
        json!({"name":"stale","group_id":"main","custom_presets":[],"prompt_revision":1}),
        &cookie,
    )
    .await
    .0;
    assert_eq!(status, StatusCode::BAD_REQUEST);
    assert_eq!(state.store.config().unwrap().keys[0].name, "enabled");
    let now = ok(&state, "GET", &path, Value::Null, &cookie).await;
    assert_eq!(now["custom_presets"], v["custom_presets"]);
    assert_eq!(now["custom_instruction_enabled"], true);
    ok(&state, "DELETE", &key, Value::Null, &cookie).await;
    assert_eq!(
        request(&state, "GET", &path, Value::Null, &cookie).await.0,
        StatusCode::NOT_FOUND
    );
    for table in ["key_prompts", "key_presets"] {
        assert_eq!(
            db.query_row(&format!("SELECT COUNT(*) FROM {table}"), [], |r| r
                .get::<_, u32>(0))
                .unwrap(),
            0
        );
    }
}

#[tokio::test]
async fn inline_pr_data_migrates_once_preserving_bodies_and_duplicate_legacy_names() {
    let (dir, state, cookie) = fixture().await;
    let (key, _) = create(&state, &cookie, json!({})).await;
    drop(state);
    let db = Connection::open(dir.path().join("zako.db")).unwrap();
    let mut raw: Value = serde_json::from_str(
        &db.query_row("SELECT value FROM config", [], |r| r.get::<_, String>(0))
            .unwrap(),
    )
    .unwrap();
    raw["keys"][0]["custom_instruction"] = json!("  retained\r\n");
    raw["keys"][0]["custom_presets"] =
        json!([{"name":"same","content":"one"},{"name":"same","content":"two"}]);
    db.execute("UPDATE config SET value=?", [raw.to_string()])
        .unwrap();
    let path = format!("{key}/prompts");
    let state = new_app(dir.path(), dir.path().join("web")).unwrap();
    let first = ok(&state, "GET", &path, Value::Null, &cookie).await;
    assert_eq!(first["custom_instruction"], "  retained\r\n");
    assert_eq!(first["custom_instruction_enabled"], true);
    assert_eq!(first["custom_presets"][0]["content"], "one");
    assert_eq!(first["custom_presets"][1]["content"], "two");
    assert_ne!(
        first["custom_presets"][0]["id"],
        first["custom_presets"][1]["id"]
    );
    drop(state);
    let again = new_app(dir.path(), dir.path().join("web")).unwrap();
    assert_eq!(ok(&again, "GET", &path, Value::Null, &cookie).await, first);
}

#[tokio::test]
async fn validate_names_unicode_limits_total_size_and_failed_writes() {
    let (_dir, state, cookie) = fixture().await;
    let limit = "🍵".repeat(100_000);
    let (key,_)=create(&state,&cookie,json!({"custom_instruction":limit,"custom_presets":[{"name":"名".repeat(64),"content":limit}]})).await;
    for mut input in [
        json!({"custom_instruction":"a".repeat(100_001)}),
        json!({"custom_instruction_enabled":true,"custom_instruction":"   "}),
        json!({"custom_presets":[{"name":" "}]}),
        json!({"custom_presets":[{"name":"n".repeat(65)}]}),
        json!({"custom_presets":[{"name":"A"},{"name":" A "}]}),
        json!({"custom_presets":[{"id":"1","name":"a"},{"id":"1","name":"b"}]}),
        json!({"custom_presets":[{"name":"n","content":"x".repeat(100_001)}]}),
        json!({"custom_presets":(0..51).map(|i|json!({"name":i.to_string()})).collect::<Vec<_>>() }),
        json!({"custom_presets":(0..16).map(|i|json!({"name":i.to_string(),"content":limit})).collect::<Vec<_>>() }),
        json!({"custom_instruction":"new","strategy_models":["not-supported"]}),
    ] {
        input["name"] = json!("bad");
        input["group_id"] = json!("main");
        assert_eq!(
            request(&state, "PUT", &key, input, &cookie).await.0,
            StatusCode::BAD_REQUEST
        );
    }
    let v = ok(
        &state,
        "GET",
        &format!("{key}/prompts"),
        Value::Null,
        &cookie,
    )
    .await;
    assert_eq!(v["prompt_revision"], 1);
    assert!(v["custom_instruction"] == limit && v["custom_presets"][0]["content"] == limit);
    assert_eq!(state.store.config().unwrap().keys[0].name, "original");
}

async fn relay(state: &Shared, key: &str, path: &str, input: Value) {
    let response = app(state.clone())
        .oneshot(
            Request::builder()
                .method("POST")
                .uri(path)
                .header("authorization", format!("Bearer {key}"))
                .header("content-type", "application/json")
                .body(Body::from(input.to_string()))
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK, "{path}");
    let bytes = to_bytes(response.into_body(), 2048).await.unwrap();
    assert!(String::from_utf8_lossy(&bytes).contains("ok"));
}

#[tokio::test]
async fn custom_text_survives_streaming_failover_and_switching_without_crossing_keys() {
    let (_dir, state, cookie) = fixture().await;
    let (tx, mut rx) = tokio::sync::mpsc::channel(16);
    let upstream=Router::new().fallback(post(move |uri:Uri,Json(body):Json<Value>|{
        let tx=tx.clone();
        async move {
            let stream=body["stream"]==true;
            tx.send(body).await.unwrap();
            if uri.path().starts_with("/fail/") {return StatusCode::SERVICE_UNAVAILABLE.into_response();}
            if !stream {return Json(json!({"id":"ok","usage":{"input_tokens":1,"output_tokens":1}})).into_response();}
            let events=match uri.path(){
                "/v1/messages"=>"event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"delta\":{\"type\":\"text_delta\",\"text\":\"ok\"}}\n\nevent: message_stop\ndata: {\"type\":\"message_stop\"}\n\n",
                "/v1/chat/completions"=>"data: {\"choices\":[{\"delta\":{\"content\":\"ok\"}}]}\n\ndata: [DONE]\n\n",
                _=>"event: response.output_text.delta\ndata: {\"type\":\"response.output_text.delta\",\"delta\":\"ok\"}\n\nevent: response.completed\ndata: {\"type\":\"response.completed\"}\n\n",
            };
            ([("content-type","text/event-stream")],events).into_response()
        }
    }));
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let task = tokio::spawn(async move {
        axum::serve(listener, upstream).await.unwrap();
    });
    let secret = state.store.seal("fixture").unwrap();
    state
        .store
        .update(|cfg| {
            cfg.settings.max_retries = 1;
            cfg.settings.failure_threshold = 1;
            cfg.settings.cooldown_seconds = 300;
            cfg.accounts.truncate(2);
            for (i, a) in cfg.accounts.iter_mut().enumerate() {
                a.endpoint = if i == 0 {
                    format!("{url}/fail")
                } else {
                    url.clone()
                };
                a.priority = i as i32;
                a.protocols = ["responses", "compact", "chat", "anthropic"]
                    .map(String::from)
                    .into();
                a.api_key = secret.clone();
            }
            Ok(())
        })
        .unwrap();
    let (key,token)=create(&state,&cookie,json!({"custom_instruction":"note","strategy_models":["glm-5.3"],"default_strategy_enabled":true,
        "custom_presets":[{"name":"idle","content":"not forwarded"}]})).await;
    let (_, other) = create(&state, &cookie, json!({})).await;
    let mut first = true;
    for (path, stream) in [
        ("/v1/responses", false),
        ("/v1/responses/compact", false),
        ("/v1/chat/completions", false),
        ("/v1/messages", false),
        ("/v1/responses", true),
        ("/v1/chat/completions", true),
        ("/v1/messages", true),
    ] {
        let mut body =
            json!({"model":"glm-5.3","stream":stream,"metadata":{"keep":true},"tools":[]});
        let messages = json!([{"role":"user","content":"hello"}]);
        if path.starts_with("/v1/responses") {
            body["instructions"] = json!("client");
            body["input"] = messages;
        } else {
            body["messages"] = messages;
            if path == "/v1/messages" {
                body["system"] = json!([{"type":"text","text":"client"}]);
            }
        }
        relay(&state, &token, path, body.clone()).await;
        let sent = rx.try_recv().unwrap();
        if first {
            assert_eq!(sent, rx.try_recv().unwrap(), "retry must not prepend twice");
            first = false;
        }
        match path {
            "/v1/messages" => body["system"]
                .as_array_mut()
                .unwrap()
                .insert(0, json!({"type":"text","text":"note"})),
            "/v1/chat/completions" => body["messages"]
                .as_array_mut()
                .unwrap()
                .insert(0, json!({"role":"system","content":"note"})),
            _ => body["instructions"] = json!("note\n\nclient"),
        }
        assert_eq!(sent, body, "{path}");
    }
    let input = json!({"model":"unknown","input":"hello"});
    relay(&state, &other, "/v1/responses", input.clone()).await;
    assert_eq!(rx.try_recv().unwrap(), input);
    ok(
        &state,
        "PUT",
        &key,
        json!({"name":"key","group_id":"main","custom_instruction_enabled":false}),
        &cookie,
    )
    .await;
    relay(&state, &token, "/v1/responses", input.clone()).await;
    assert!(rx.try_recv().unwrap()["instructions"] == profiles::DEFAULT_INSTRUCTION);
    relay(
        &state,
        &token,
        "/v1/responses",
        json!({"model":"glm-5.3","input":"test"}),
    )
    .await;
    let cfg = state.store.config().unwrap();
    let profile = profiles::find(&cfg.keys[0].profile_ids[0]).unwrap();
    assert!(rx.try_recv().unwrap()["instructions"] == profile.instruction);
    ok(
        &state,
        "PUT",
        &key,
        json!({"name":"key","group_id":"main","custom_instruction_enabled":true}),
        &cookie,
    )
    .await;
    relay(&state, &token, "/v1/responses", input).await;
    assert_eq!(rx.try_recv().unwrap()["instructions"], "note");
    task.abort();
}

#[tokio::test]
async fn editing_an_override_while_models_are_offline_preserves_bindings_until_explicitly_cleared()
{
    let (_dir, state, cookie) = fixture().await;
    let (key, _) = create(&state, &cookie, json!({"strategy_models":["glm-5.3"]})).await;
    let before = state.store.config().unwrap().keys[0].profile_ids.clone();
    assert!(!before.is_empty());
    state
        .store
        .update(|cfg| {
            cfg.accounts.clear();
            Ok(())
        })
        .unwrap();
    for text in ["note", ""] {
        ok(
            &state,
            "PUT",
            &key,
            json!({"name":"test","group_id":"main","custom_instruction":text}),
            &cookie,
        )
        .await;
        assert_eq!(state.store.config().unwrap().keys[0].profile_ids, before);
    }
    let details = ok(
        &state,
        "GET",
        &format!("{key}/prompts"),
        Value::Null,
        &cookie,
    )
    .await;
    assert_eq!(details["custom_instruction_enabled"], false);
    ok(
        &state,
        "PUT",
        &key,
        json!({"name":"test","group_id":"main","strategy_models":[]}),
        &cookie,
    )
    .await;
    assert!(state.store.config().unwrap().keys[0].profile_ids.is_empty());
}
