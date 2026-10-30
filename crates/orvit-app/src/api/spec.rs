//! 라우트 표로 만드는 문서: OpenAPI, capabilities, MCP 도구 목록

use serde_json::{Map, Value, json};

use super::events;
use super::http::MAX_BODY;
use super::routes::{Handler, ROUTES, Route, path_params};
use super::server::Ctx;
use super::{API_VERSION, TOKEN_FILE};

/// JSON 응답을 주는 작업들 (SSE, openapi.json 제외)
pub fn operations() -> impl Iterator<Item = &'static Route> {
    ROUTES.iter().filter(|r| matches!(r.handler, Handler::Json(_)))
}

pub fn capabilities() -> Value {
    let ops: Vec<Value> = operations()
        .map(|r| {
            json!({
                "name": r.name,
                "method": r.method,
                "path": r.path,
                "summary": r.summary,
                "input_schema": (r.input)(),
                "annotations": r.kind.annotations(),
                "requires_token": !r.public,
                "timeout_s": r.timeout,
            })
        })
        .collect();
    json!({
        "api_version": API_VERSION,
        "app_version": env!("CARGO_PKG_VERSION"),
        "auth": { "scheme": "Bearer", "header": "Authorization", "token_file": TOKEN_FILE, "browser_origin_allowed": false },
        "limits": { "body_bytes": MAX_BODY, "sse_clients": events::MAX_CLIENTS },
        "envelope": { "ok": "{ok:true, data, ts}", "error": "{ok:false, error:{code, message, details?}, ts}" },
        "operations": ops,
        "events": { "path": "/v1/events", "transport": "SSE", "topics": events::TOPICS },
        "mcp": { "command": "orvit mcp", "transport": "stdio" },
    })
}

/// MCP `tools/list`
pub fn tools() -> Vec<Value> {
    operations()
        .filter(|r| r.name != "get_capabilities")
        .map(|r| {
            json!({
                "name": r.name,
                "description": r.summary,
                "inputSchema": (r.input)(),
                "annotations": r.kind.annotations(),
            })
        })
        .collect()
}

pub fn openapi(ctx: &Ctx) -> Value {
    let mut paths = Map::new();
    for r in ROUTES {
        let input = (r.input)();
        let props = input["properties"].as_object().cloned().unwrap_or_default();
        let required: Vec<&str> =
            input["required"].as_array().map(|a| a.iter().filter_map(Value::as_str).collect()).unwrap_or_default();
        let in_path: Vec<&str> = path_params(r.path).collect();
        let mut params: Vec<Value> = in_path
            .iter()
            .map(|p| json!({ "name": p, "in": "path", "required": true, "schema": props.get(*p).cloned().unwrap_or(json!({"type": "string"})) }))
            .collect();
        let rest: Map<String, Value> = props.into_iter().filter(|(k, _)| !in_path.contains(&k.as_str())).collect();
        let mut op = json!({
            "operationId": r.name,
            "summary": r.summary,
            "responses": {
                "200": { "description": "{ok:true, data, ts}" },
                "default": { "description": "{ok:false, error:{code, message, details?}, ts}" },
            },
        });
        if !r.public {
            op["security"] = json!([{ "bearer": [] }]);
        }
        if r.method == "GET" || r.method == "DELETE" {
            for (k, s) in &rest {
                params.push(json!({ "name": k, "in": "query", "required": required.contains(&k.as_str()), "schema": s }));
            }
        } else if !rest.is_empty() {
            let req: Vec<&str> = required.iter().copied().filter(|k| rest.contains_key(*k)).collect();
            op["requestBody"] = json!({
                "required": !req.is_empty(),
                "content": { "application/json": { "schema": { "type": "object", "properties": rest, "required": req } } },
            });
        }
        if matches!(r.handler, Handler::Stream(_)) {
            op["responses"]["200"] = json!({ "description": "text/event-stream" });
        }
        if !params.is_empty() {
            op["parameters"] = json!(params);
        }
        let entry = paths.entry(r.path.to_string()).or_insert_with(|| json!({}));
        entry[r.method.to_ascii_lowercase()] = op;
    }
    json!({
        "openapi": "3.1.0",
        "info": { "title": "Orvit Protocol 로컬 API", "version": format!("{API_VERSION} (app {})", env!("CARGO_PKG_VERSION")) },
        "servers": [{ "url": format!("http://127.0.0.1:{}", ctx.status().port) }],
        "components": { "securitySchemes": { "bearer": { "type": "http", "scheme": "bearer" } } },
        "paths": paths,
    })
}
