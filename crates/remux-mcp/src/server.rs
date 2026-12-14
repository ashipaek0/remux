//! Minimal MCP (JSON-RPC 2.0 over newline-delimited stdio) server.

use crate::guard::{self, Mode, Safety};
use crate::tools::{self, Method, ToolSpec};
use serde_json::{Map, Value, json};

const PROTOCOL_VERSION: &str = "2025-06-18";
const MAX_OUTPUT: usize = 100_000;
const RAW_TOOL: &str = "remux_api_request";

pub struct Server {
    http: reqwest::Client,
    base: String,
    token: String,
    mode: Mode,
}

impl Server {
    pub fn new(base: &str, token: String, mode: Mode) -> Self {
        Self {
            http: reqwest::Client::new(),
            base: base
                .trim_end_matches('/')
                .to_string(),
            token,
            mode,
        }
    }

    /// Handle one JSON-RPC message. Returns `None` for notifications.
    pub async fn handle(&self, msg: Value) -> Option<Value> {
        let id = msg
            .get("id")
            .cloned();
        let method = msg
            .get("method")
            .and_then(Value::as_str)
            .unwrap_or("");
        let params = msg
            .get("params")
            .cloned()
            .unwrap_or(Value::Null);
        let id = match id {
            Some(id) => id,
            None => return None, // notification
        };
        let result = match method {
            "initialize" => Ok(json!({
                "protocolVersion": PROTOCOL_VERSION,
                "capabilities": {"tools": {}},
                "serverInfo": {"name": "remux-mcp", "version": env!("CARGO_PKG_VERSION")},
                "instructions": format!("Administers a Remux server. Current mode: {}. Destructive tools need mode=full and confirm=true.", self.mode),
            })),
            "ping" => Ok(json!({})),
            "tools/list" => Ok(json!({"tools": self.list_tools()})),
            "tools/call" => Ok(self
                .call_tool(&params)
                .await),
            other => Err((-32601, format!("method not found: {other}"))),
        };
        Some(match result {
            Ok(r) => json!({"jsonrpc": "2.0", "id": id, "result": r}),
            Err((code, message)) => {
                json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
            }
        })
    }

    /// Only tools the current mode allows are advertised.
    fn list_tools(&self) -> Vec<Value> {
        let mut out: Vec<Value> = tools::all()
            .into_iter()
            .filter(|t| self.mode >= guard::required_mode(t.safety, t.secret))
            .map(|t| {
                json!({
                    "name": t.name,
                    "description": describe(&t),
                    "inputSchema": t.input_schema(),
                })
            })
            .collect();
        if self.mode == Mode::Full {
            out.push(json!({
                "name": RAW_TOOL,
                "description": "[DESTRUCTIVE if not GET] Call any Remux/Jellyfin endpoint directly. Non-GET calls need confirm=true.",
                "inputSchema": {"type": "object", "required": ["method", "path"], "properties": {
                    "method": {"type": "string", "enum": ["GET","POST","PUT","PATCH","DELETE"]},
                    "path": {"type": "string", "description": "Path starting with /, may include a query string"},
                    "body": {"type": "object"},
                    "confirm": {"type": "boolean"}
                }},
            }));
        }
        out
    }

    async fn call_tool(&self, params: &Value) -> Value {
        let name = params
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or("");
        let empty = Value::Object(Map::new());
        let args = params
            .get("arguments")
            .unwrap_or(&empty);
        match self
            .run(name, args)
            .await
        {
            Ok(text) => json!({"content": [{"type": "text", "text": text}]}),
            Err(e) => {
                json!({"isError": true, "content": [{"type": "text", "text": e}]})
            }
        }
    }

    async fn run(&self, name: &str, args: &Value) -> Result<String, String> {
        let confirmed = args
            .get("confirm")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        if name == RAW_TOOL {
            return self
                .run_raw(args, confirmed)
                .await;
        }
        let spec = tools::find(name).ok_or_else(|| format!("unknown tool `{name}`"))?;
        let mut safety = spec.safety;
        if spec.name == "task_run"
            && args
                .get("task_id")
                .and_then(Value::as_str)
                .is_some_and(tools::task_is_destructive)
        {
            safety = Safety::Destructive;
        }
        guard::check(spec.name, safety, spec.secret, self.mode, confirmed)
            .map_err(|e| e.to_string())?;
        let (path, body) = build_request(&spec, args)?;
        if spec.name == "api_key_delete"
            && args
                .get("key")
                .and_then(Value::as_str)
                == Some(&self.token)
        {
            return Err(
                "refusing to revoke the API key this MCP server is using".into()
            );
        }
        self.send(spec.method, &path, body)
            .await
    }

    async fn run_raw(&self, args: &Value, confirmed: bool) -> Result<String, String> {
        let method = match args
            .get("method")
            .and_then(Value::as_str)
            .map(str::to_ascii_uppercase)
            .as_deref()
        {
            Some("GET") => Method::Get,
            Some("POST") => Method::Post,
            Some("PUT") => Method::Put,
            Some("PATCH") => Method::Patch,
            Some("DELETE") => Method::Delete,
            _ => return Err("`method` must be GET, POST, PUT, PATCH or DELETE".into()),
        };
        let path = args
            .get("path")
            .and_then(Value::as_str)
            .unwrap_or("");
        if !path.starts_with('/') || path.starts_with("//") || path.contains("://") {
            return Err(
                "`path` must be a server-relative path starting with a single /".into(),
            );
        }
        let safety = if method == Method::Get {
            Safety::Read
        } else {
            Safety::Destructive
        };
        guard::check(RAW_TOOL, safety, false, self.mode, confirmed)
            .map_err(|e| e.to_string())?;
        if path
            .to_ascii_lowercase()
            .contains("/auth/keys/")
            && path.contains(&*self.token)
        {
            return Err(
                "refusing to revoke the API key this MCP server is using".into()
            );
        }
        self.send(
            method,
            path,
            args.get("body")
                .cloned(),
        )
        .await
    }

    async fn send(
        &self,
        method: Method,
        path: &str,
        body: Option<Value>,
    ) -> Result<String, String> {
        let url = format!("{}{}", self.base, path);
        let m = reqwest::Method::from_bytes(
            method
                .as_str()
                .as_bytes(),
        )
        .expect("valid method");
        let mut req = self
            .http
            .request(m, &url)
            .header("X-Emby-Token", &self.token);
        if let Some(b) = body {
            req = req.json(&b);
        }
        let resp = req
            .send()
            .await
            .map_err(|e| format!("request failed: {e}"))?;
        let status = resp.status();
        let mut text = resp
            .text()
            .await
            .map_err(|e| format!("reading response: {e}"))?;
        if text.len() > MAX_OUTPUT {
            let mut cut = MAX_OUTPUT;
            while !text.is_char_boundary(cut) {
                cut -= 1;
            }
            text.truncate(cut);
            text.push_str("\n…[truncated]");
        }
        if status.is_success() {
            Ok(if text.is_empty() {
                format!("{status}")
            } else {
                text
            })
        } else {
            Err(format!("{status}: {text}"))
        }
    }
}

fn describe(t: &ToolSpec) -> String {
    let tag = match (t.safety, t.secret) {
        (Safety::Destructive, _) => "[DESTRUCTIVE: needs confirm=true] ",
        (Safety::Write, _) => "[WRITE] ",
        (Safety::Read, true) => "[SENSITIVE READ] ",
        _ => "",
    };
    format!("{tag}{}", t.description)
}

/// Turn tool arguments into a request path (with query string) and body.
pub fn build_request(
    spec: &ToolSpec,
    args: &Value,
) -> Result<(String, Option<Value>), String> {
    let get = |k: &str| args.get(k);
    let scalar = |v: &Value| match v {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    };
    let mut path = spec
        .path
        .to_string();
    for p in spec.path_params() {
        let v = get(p)
            .and_then(scalar)
            .ok_or_else(|| format!("missing required argument `{p}`"))?;
        if v.is_empty() {
            return Err(format!("argument `{p}` must not be empty"));
        }
        path = path.replace(&format!("{{{p}}}"), &urlencoding::encode(&v));
    }
    let mut pairs = vec![];
    for k in spec.required_query {
        let v = get(k)
            .and_then(scalar)
            .ok_or_else(|| format!("missing required argument `{k}`"))?;
        pairs.push(format!("{k}={}", urlencoding::encode(&v)));
    }
    for k in spec.query {
        if let Some(v) = get(k).and_then(scalar) {
            pairs.push(format!("{k}={}", urlencoding::encode(&v)));
        }
    }
    if !pairs.is_empty() {
        path.push('?');
        path.push_str(&pairs.join("&"));
    }
    let body = if spec.body {
        get("body").cloned()
    } else {
        None
    };
    Ok((path, body))
}

#[cfg(test)]
mod tests {
    use super::*;
    use httpmock::prelude::*;

    fn server(url: &str, mode: Mode) -> Server {
        Server::new(url, "tok".into(), mode)
    }

    async fn call(s: &Server, name: &str, args: Value) -> Value {
        s.handle(json!({"jsonrpc":"2.0","id":1,"method":"tools/call","params":{"name":name,"arguments":args}}))
            .await
            .unwrap()["result"]
            .clone()
    }

    #[test]
    fn builds_path_and_query_with_encoding() {
        let spec = tools::find("items_list").unwrap();
        let (p, _) = build_request(
            &spec,
            &json!({"user_id":"a b","searchTerm":"x&y","limit":5}),
        )
        .unwrap();
        assert_eq!(p, "/users/a%20b/items?searchTerm=x%26y&limit=5");
    }

    #[test]
    fn missing_path_param_is_an_error() {
        let spec = tools::find("item_get").unwrap();
        assert!(build_request(&spec, &json!({"user_id":"u"})).is_err());
    }

    #[test]
    fn path_param_cannot_escape_segment() {
        let spec = tools::find("addon_get").unwrap();
        let (p, _) = build_request(&spec, &json!({"id":"../system/shutdown"})).unwrap();
        assert_eq!(p, "/addons/..%2Fsystem%2Fshutdown");
    }

    #[tokio::test]
    async fn readonly_hides_and_blocks_writes() {
        let s = server("http://127.0.0.1:1", Mode::ReadOnly);
        let list = s
            .handle(json!({"jsonrpc":"2.0","id":1,"method":"tools/list"}))
            .await
            .unwrap();
        let names: Vec<_> = list["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| {
                t["name"]
                    .as_str()
                    .unwrap()
            })
            .collect();
        assert!(names.contains(&"system_info"));
        assert!(!names.contains(&"system_restart"));
        assert!(!names.contains(&RAW_TOOL));
        let r = call(&s, "system_restart", json!({"confirm": true})).await;
        assert_eq!(r["isError"], true);
    }

    #[tokio::test]
    async fn purge_tasks_are_refused_in_standard_mode() {
        // Unreachable URL: the guard must reject before any request is made.
        let s = server("http://127.0.0.1:1", Mode::Standard);
        let r = call(
            &s,
            "task_run",
            json!({"task_id": "PurgeMedia", "confirm": true}),
        )
        .await;
        assert_eq!(r["isError"], true);
        let text = r["content"][0]["text"]
            .as_str()
            .unwrap();
        assert!(text.contains("needs REMUX_MCP_MODE=full"), "{text}");
    }

    #[tokio::test]
    async fn destructive_requires_confirm_and_sends_token() {
        let srv = MockServer::start();
        let m = srv.mock(|when, then| {
            when.method(DELETE)
                .path("/items/abc")
                .header("X-Emby-Token", "tok");
            then.status(204);
        });
        let s = server(&srv.base_url(), Mode::Full);
        let r = call(&s, "item_delete", json!({"id":"abc"})).await;
        assert_eq!(r["isError"], true);
        m.assert_hits(0);
        let r = call(&s, "item_delete", json!({"id":"abc","confirm":true})).await;
        assert!(
            r.get("isError")
                .is_none(),
            "{r}"
        );
        m.assert_hits(1);
    }

    #[tokio::test]
    async fn refuses_to_revoke_own_key() {
        let s = server("http://127.0.0.1:1", Mode::Full);
        let r = call(&s, "api_key_delete", json!({"key":"tok","confirm":true})).await;
        assert_eq!(r["isError"], true);
        assert!(
            r["content"][0]["text"]
                .as_str()
                .unwrap()
                .contains("refusing")
        );
    }

    #[tokio::test]
    async fn raw_rejects_absolute_urls() {
        let s = server("http://127.0.0.1:1", Mode::Full);
        let r = call(
            &s,
            RAW_TOOL,
            json!({"method":"GET","path":"http://evil.example/x"}),
        )
        .await;
        assert_eq!(r["isError"], true);
        let r = call(
            &s,
            RAW_TOOL,
            json!({"method":"GET","path":"//evil.example/x"}),
        )
        .await;
        assert_eq!(r["isError"], true);
    }

    #[tokio::test]
    async fn notifications_get_no_reply() {
        let s = server("http://127.0.0.1:1", Mode::ReadOnly);
        assert!(
            s.handle(json!({"jsonrpc":"2.0","method":"notifications/initialized"}))
                .await
                .is_none()
        );
    }
}
