use crate::config::{find_project, load_registry};
use crate::detect::{detect_all, homebrew_prefix, resolve_php_binary};
use crate::services;
use anyhow::Result;
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};
use std::process::Command;

fn tool_definitions() -> Value {
    json!([
        {
            "name": "litebox_status",
            "description": "Get live status, ports, RAM usage, and running services for all LiteBox projects or a specific project.",
            "inputSchema": {
                "type": "object",
                "properties": {
                    "project": { "type": "string", "description": "Optional project id or name" }
                }
            }
        },
        {
            "name": "litebox_up",
            "description": "Start all enabled services for a LiteBox project (or a single service).",
            "inputSchema": {
                "type": "object",
                "required": ["project"],
                "properties": {
                    "project": { "type": "string", "description": "Project id or name" },
                    "service": { "type": "string", "description": "Optional single service: php, mysql, postgres, redis, mailpit, phpmyadmin, minio, meilisearch, or worker:<name>" }
                }
            }
        },
        {
            "name": "litebox_down",
            "description": "Stop all services for a LiteBox project (or a single service).",
            "inputSchema": {
                "type": "object",
                "required": ["project"],
                "properties": {
                    "project": { "type": "string", "description": "Project id or name" },
                    "service": { "type": "string", "description": "Optional single service name" }
                }
            }
        },
        {
            "name": "litebox_restart",
            "description": "Restart a LiteBox project or a specific service.",
            "inputSchema": {
                "type": "object",
                "required": ["project"],
                "properties": {
                    "project": { "type": "string", "description": "Project id or name" },
                    "service": { "type": "string", "description": "Optional single service name" }
                }
            }
        },
        {
            "name": "litebox_logs",
            "description": "Read recent log lines for a LiteBox project and service.",
            "inputSchema": {
                "type": "object",
                "required": ["project"],
                "properties": {
                    "project": { "type": "string", "description": "Project id or name" },
                    "service": { "type": "string", "description": "Service name or 'all' (default: 'all')" },
                    "lines": { "type": "integer", "description": "Number of lines to tail (default: 100)" }
                }
            }
        },
        {
            "name": "litebox_fix_ports",
            "description": "Automatically resolve port conflicts for stopped services in a LiteBox project.",
            "inputSchema": {
                "type": "object",
                "required": ["project"],
                "properties": {
                    "project": { "type": "string", "description": "Project id or name" }
                }
            }
        },
        {
            "name": "litebox_doctor",
            "description": "Check Homebrew runtimes, Port 80/443 bridges, wildcard *.test DNS, and Docker CLI compatibility health.",
            "inputSchema": {
                "type": "object",
                "properties": {}
            }
        },
        {
            "name": "litebox_snapshot_list",
            "description": "List saved compressed database snapshots for a project.",
            "inputSchema": {
                "type": "object",
                "required": ["project"],
                "properties": {
                    "project": { "type": "string", "description": "Project id or name" }
                }
            }
        },
        {
            "name": "litebox_snapshot_create",
            "description": "Create a compressed .sql.gz database snapshot for a project.",
            "inputSchema": {
                "type": "object",
                "required": ["project"],
                "properties": {
                    "project": { "type": "string", "description": "Project id or name" },
                    "label": { "type": "string", "description": "Optional short label (e.g. 'before-migration')" },
                    "engine": { "type": "string", "description": "Optional DB engine: mysql or postgres" }
                }
            }
        },
        {
            "name": "litebox_snapshot_restore",
            "description": "Restore a saved database snapshot into a project.",
            "inputSchema": {
                "type": "object",
                "required": ["project", "snapshot"],
                "properties": {
                    "project": { "type": "string", "description": "Project id or name" },
                    "snapshot": { "type": "string", "description": "Snapshot filename/id from litebox_snapshot_list" }
                }
            }
        },
        {
            "name": "litebox_share_start",
            "description": "Start a temporary public HTTPS tunnel (Cloudflare Quick Tunnel) for a project.",
            "inputSchema": {
                "type": "object",
                "required": ["project"],
                "properties": {
                    "project": { "type": "string", "description": "Project id or name" }
                }
            }
        },
        {
            "name": "litebox_share_stop",
            "description": "Stop the active public tunnel for a project.",
            "inputSchema": {
                "type": "object",
                "required": ["project"],
                "properties": {
                    "project": { "type": "string", "description": "Project id or name" }
                }
            }
        },
        {
            "name": "litebox_exec",
            "description": "Run a shell command inside a LiteBox project directory with the project's configured PHP version prepended to PATH (e.g. 'php artisan migrate', 'composer test').",
            "inputSchema": {
                "type": "object",
                "required": ["project", "command"],
                "properties": {
                    "project": { "type": "string", "description": "Project id or name" },
                    "command": { "type": "string", "description": "Shell command to execute" }
                }
            }
        }
    ])
}

fn call_tool(name: &str, args: &Value) -> Result<Value> {
    match name {
        "litebox_status" => {
            if let Some(proj_name) = args.get("project").and_then(|v| v.as_str()) {
                let reg = load_registry()?;
                let p = find_project(&reg, proj_name)?;
                let st = services::project_status(p)?;
                Ok(serde_json::to_value(st)?)
            } else {
                let st = services::global_status()?;
                Ok(serde_json::to_value(st)?)
            }
        }
        "litebox_up" => {
            let proj_name = args
                .get("project")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("Missing required argument 'project'"))?;
            let reg = load_registry()?;
            let p = find_project(&reg, proj_name)?;
            if let Some(svc) = args.get("service").and_then(|v| v.as_str()) {
                let pid = services::start_service(p, svc)?;
                Ok(json!({ "ok": true, "project": p.id, "service": svc, "pid": pid }))
            } else {
                let st = services::start_project(p)?;
                Ok(serde_json::to_value(st)?)
            }
        }
        "litebox_down" => {
            let proj_name = args
                .get("project")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("Missing required argument 'project'"))?;
            let reg = load_registry()?;
            let p = find_project(&reg, proj_name)?;
            if let Some(svc) = args.get("service").and_then(|v| v.as_str()) {
                let stopped = services::stop_service(&p.id, svc)?;
                Ok(json!({ "ok": true, "project": p.id, "service": svc, "stopped": stopped }))
            } else {
                let st = services::stop_project(p)?;
                Ok(serde_json::to_value(st)?)
            }
        }
        "litebox_restart" => {
            let proj_name = args
                .get("project")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("Missing required argument 'project'"))?;
            let reg = load_registry()?;
            let p = find_project(&reg, proj_name)?;
            if let Some(svc) = args.get("service").and_then(|v| v.as_str()) {
                let _ = services::stop_service(&p.id, svc);
                let pid = services::start_service(p, svc)?;
                Ok(json!({ "ok": true, "project": p.id, "service": svc, "pid": pid }))
            } else {
                let _ = services::stop_project(p);
                let st = services::start_project(p)?;
                Ok(serde_json::to_value(st)?)
            }
        }
        "litebox_logs" => {
            let proj_name = args
                .get("project")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("Missing required argument 'project'"))?;
            let svc = args.get("service").and_then(|v| v.as_str()).unwrap_or("all");
            let lines = args.get("lines").and_then(|v| v.as_u64()).unwrap_or(100) as usize;
            let reg = load_registry()?;
            let p = find_project(&reg, proj_name)?;
            let text = services::read_logs(&p.id, svc, lines)?;
            Ok(json!({ "project": p.id, "service": svc, "logs": text }))
        }
        "litebox_fix_ports" => {
            let proj_name = args
                .get("project")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("Missing required argument 'project'"))?;
            let reg = load_registry()?;
            let p = find_project(&reg, proj_name)?;
            let updated = services::auto_fix_ports(p)?;
            let _ = services::sync_proxy_routes();
            Ok(serde_json::to_value(updated)?)
        }
        "litebox_doctor" => {
            let report = detect_all();
            let tls = services::tls_status().ok();
            let dns = services::dns_status();
            let port80 = services::is_port80_helper_installed();
            Ok(json!({
                "brew_installed": report.brew_installed,
                "php_versions": report.php_versions.len(),
                "mysql_installed": report.mysql.installed,
                "postgres_installed": report.postgres.installed,
                "redis_installed": report.redis.installed,
                "mailpit_installed": report.mailpit.installed,
                "minio_installed": report.minio.installed,
                "meilisearch_installed": report.meilisearch.installed,
                "cloudflared_installed": report.cloudflared.installed,
                "port80_bridge_installed": port80,
                "tls": tls,
                "dns": dns,
            }))
        }
        "litebox_snapshot_list" => {
            let proj_name = args
                .get("project")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("Missing required argument 'project'"))?;
            let reg = load_registry()?;
            let p = find_project(&reg, proj_name)?;
            let list = services::list_snapshots(p)?;
            Ok(serde_json::to_value(list)?)
        }
        "litebox_snapshot_create" => {
            let proj_name = args
                .get("project")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("Missing required argument 'project'"))?;
            let label = args.get("label").and_then(|v| v.as_str());
            let engine = args.get("engine").and_then(|v| v.as_str());
            let reg = load_registry()?;
            let p = find_project(&reg, proj_name)?;
            let info = services::create_snapshot(p, label, engine)?;
            Ok(serde_json::to_value(info)?)
        }
        "litebox_snapshot_restore" => {
            let proj_name = args
                .get("project")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("Missing required argument 'project'"))?;
            let snapshot = args
                .get("snapshot")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("Missing required argument 'snapshot'"))?;
            let reg = load_registry()?;
            let p = find_project(&reg, proj_name)?;
            services::restore_snapshot(p, snapshot)?;
            Ok(json!({ "ok": true, "project": p.id, "restored": snapshot }))
        }
        "litebox_share_start" => {
            let proj_name = args
                .get("project")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("Missing required argument 'project'"))?;
            let reg = load_registry()?;
            let p = find_project(&reg, proj_name)?;
            let st = services::start_share(p)?;
            Ok(serde_json::to_value(st)?)
        }
        "litebox_share_stop" => {
            let proj_name = args
                .get("project")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("Missing required argument 'project'"))?;
            let reg = load_registry()?;
            let p = find_project(&reg, proj_name)?;
            let st = services::stop_share(p)?;
            Ok(serde_json::to_value(st)?)
        }
        "litebox_exec" => {
            let proj_name = args
                .get("project")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("Missing required argument 'project'"))?;
            let command = args
                .get("command")
                .and_then(|v| v.as_str())
                .ok_or_else(|| anyhow::anyhow!("Missing required argument 'command'"))?;
            let reg = load_registry()?;
            let p = find_project(&reg, proj_name)?;
            let prefix = homebrew_prefix();
            let existing_path = std::env::var("PATH").unwrap_or_default();
            let php_dir = resolve_php_binary(&p.php.version)
                .and_then(|b| b.parent().map(|d| d.to_string_lossy().to_string()))
                .unwrap_or_default();
            let path_env = if php_dir.is_empty() {
                format!("{}/bin:{}/sbin:{}", prefix.display(), prefix.display(), existing_path)
            } else {
                format!("{}:{}/bin:{}/sbin:{}", php_dir, prefix.display(), prefix.display(), existing_path)
            };
            let out = Command::new("/bin/sh")
                .args(["-lc", command])
                .current_dir(&p.path)
                .env("PATH", path_env)
                .output()?;
            Ok(json!({
                "exit_code": out.status.code().unwrap_or(-1),
                "stdout": String::from_utf8_lossy(&out.stdout),
                "stderr": String::from_utf8_lossy(&out.stderr),
            }))
        }
        other => anyhow::bail!("Unknown MCP tool '{}'", other),
    }
}

pub fn handle_jsonrpc_message(msg: &Value) -> Option<Value> {
    let id = msg.get("id").cloned();
    let method = msg.get("method").and_then(|m| m.as_str()).unwrap_or("");

    // Notifications have no id and expect no reply
    if id.is_none() || method.starts_with("notifications/") {
        return None;
    }

    let id_val = id.unwrap_or(Value::Null);
    match method {
        "initialize" => Some(json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "result": {
                "protocolVersion": "2024-11-05",
                "capabilities": {
                    "tools": {}
                },
                "serverInfo": {
                    "name": "litebox",
                    "version": env!("CARGO_PKG_VERSION")
                }
            }
        })),
        "ping" => Some(json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "result": {}
        })),
        "tools/list" => Some(json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "result": {
                "tools": tool_definitions()
            }
        })),
        "tools/call" => {
            let params = msg.get("params").cloned().unwrap_or(Value::Null);
            let tool_name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
            let tool_args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
            match call_tool(tool_name, &tool_args) {
                Ok(val) => {
                    let text = serde_json::to_string_pretty(&val).unwrap_or_else(|_| val.to_string());
                    Some(json!({
                        "jsonrpc": "2.0",
                        "id": id_val,
                        "result": {
                            "content": [{ "type": "text", "text": text }],
                            "isError": false
                        }
                    }))
                }
                Err(e) => Some(json!({
                    "jsonrpc": "2.0",
                    "id": id_val,
                    "result": {
                        "content": [{ "type": "text", "text": format!("Error: {}", e) }],
                        "isError": true
                    }
                })),
            }
        }
        _ => Some(json!({
            "jsonrpc": "2.0",
            "id": id_val,
            "error": {
                "code": -32601,
                "message": format!("Method not found: {}", method)
            }
        })),
    }
}

/// Runs the local stdio MCP server (`litebox mcp`).
pub fn run_mcp_server() -> Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut out = stdout.lock();

    for line in stdin.lock().lines() {
        let Ok(raw) = line else {
            break;
        };
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            continue;
        }
        let parsed: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(e) => {
                let err_resp = json!({
                    "jsonrpc": "2.0",
                    "id": Value::Null,
                    "error": { "code": -32700, "message": format!("Parse error: {}", e) }
                });
                let _ = writeln!(out, "{}", err_resp);
                let _ = out.flush();
                continue;
            }
        };
        if let Some(resp) = handle_jsonrpc_message(&parsed) {
            let _ = writeln!(out, "{}", resp);
            let _ = out.flush();
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_initialize_and_list_tools() {
        let init_req = json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}});
        let init_resp = handle_jsonrpc_message(&init_req).unwrap();
        assert_eq!(init_resp["result"]["serverInfo"]["name"], "litebox");

        let list_req = json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"});
        let list_resp = handle_jsonrpc_message(&list_req).unwrap();
        let tools = list_resp["result"]["tools"].as_array().unwrap();
        assert!(tools.iter().any(|t| t["name"] == "litebox_status"));
        assert!(tools.iter().any(|t| t["name"] == "litebox_snapshot_create"));
        assert!(tools.iter().any(|t| t["name"] == "litebox_exec"));
    }

    #[test]
    fn mcp_notifications_produce_no_response() {
        let notif = json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
        assert!(handle_jsonrpc_message(&notif).is_none());
    }
}
