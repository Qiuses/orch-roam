use crate::roam_ops::find_cli;
use chrono::Local;
use serde_json::{json, Value};
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};
use std::process::Command;

pub fn run_stdio(orch_home: PathBuf) {
    let agy_bin = find_cli("agy");
    let codex_bin = find_cli("codex");
    let tools = build_tool_catalog(agy_bin.is_some(), codex_bin.is_some());

    let instructions = format!(
        "[Personal Orchestrator 专用 MCP] 本连接器独立承载用户的长期个人 Agent 灵魂（目录：{}），\
        与宿主其他环境隔离。新会话请优先调用 orch_bootstrap_context 读取用户画像与习惯；\
        沉淀跨机器习惯或避坑经验必须调用 orch_memory_add_habit / orch_memory_log_decision，\
        切勿仅写入宿主私有记忆。",
        orch_home.display()
    );

    let stdin = io::stdin();
    let mut stdout = io::stdout();

    for line_res in stdin.lock().lines() {
        let line = match line_res {
            Ok(l) => l,
            Err(_) => break,
        };
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let msg: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(_) => continue,
        };

        let req_id = match msg.get("id") {
            Some(id) if !id.is_null() => id.clone(),
            _ => continue, // notification
        };
        let method = msg.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));

        let resp = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": { "tools": {} },
                    "serverInfo": { "name": "my-orchestrator", "version": "2.0.0-native" },
                    "instructions": instructions
                }
            }),
            "ping" => json!({ "jsonrpc": "2.0", "id": req_id, "result": {} }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": { "tools": tools }
            }),
            "tools/call" => {
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));
                let res = handle_tool_call(&orch_home, name, &args, agy_bin.as_deref(), codex_bin.as_deref());
                json!({ "jsonrpc": "2.0", "id": req_id, "result": res })
            }
            _ => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "error": { "code": -32601, "message": format!("Method not found: {}", method) }
            }),
        };

        let _ = writeln!(stdout, "{}", resp);
        let _ = stdout.flush();
    }
}

fn build_tool_catalog(has_agy: bool, has_codex: bool) -> Vec<Value> {
    let tag = "[Personal Orchestrator 专用]";
    let mut tools = vec![
        json!({
            "name": "orch_bootstrap_context",
            "description": format!("{} 新会话首选调用：一次性加载用户核心画像(profile.md)、习惯(habits.md)与当前可用子引擎状态。", tag),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "include_protocol": { "type": "boolean", "description": "是否附带完整 PROTOCOL.md" }
                }
            }
        }),
        json!({
            "name": "orch_memory_search",
            "description": format!("{} 跨 profile / habits / decisions / episodes 检索关键词。", tag),
            "inputSchema": {
                "type": "object",
                "properties": { "keyword": { "type": "string" } },
                "required": ["keyword"]
            }
        }),
        json!({
            "name": "orch_memory_add_habit",
            "description": format!("{} 将跨机器可复用的习惯或避坑经验写入 memory/habits.md 并记入进化日志。", tag),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "category": { "type": "string", "description": "编排与调度 / 编码与工程 / 表达与交付 / 避坑与禁忌" },
                    "text": { "type": "string" },
                    "reason": { "type": "string" }
                },
                "required": ["category", "text"]
            }
        }),
        json!({
            "name": "orch_memory_log_decision",
            "description": format!("{} 向 memory/decisions.jsonl 追加一条结构化决策或用户纠正。", tag),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "domain": { "type": "string" },
                    "rule": { "type": "string" },
                    "trigger": { "type": "string" },
                    "confidence": { "type": "string", "enum": ["high", "med", "low"] }
                },
                "required": ["domain", "rule", "trigger"]
            }
        }),
        json!({
            "name": "orch_health",
            "description": format!("{} 检查当前灵魂目录路径、记忆规模与本机可用子引擎状态。", tag),
            "inputSchema": { "type": "object", "properties": {} }
        }),
    ];

    if has_agy {
        tools.push(json!({
            "name": "orch_agy_list_models",
            "description": format!("{} [Antigravity] 列出本机 agy 可用模型。", tag),
            "inputSchema": { "type": "object", "properties": {} }
        }));
        tools.push(json!({
            "name": "orch_agy_run",
            "description": format!("{} [Antigravity] 调用本机 agy --print 执行全模态/深度推理任务。", tag),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "prompt": { "type": "string" },
                    "model": { "type": "string" }
                },
                "required": ["prompt"]
            }
        }));
    }

    if has_codex {
        tools.push(json!({
            "name": "orch_codex_run",
            "description": format!("{} [Codex] 调用本机 codex exec 执行只读审查或定向脚本任务。", tag),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "prompt": { "type": "string" },
                    "cwd": { "type": "string" },
                    "sandbox": { "type": "string", "enum": ["read-only", "workspace-write"] },
                    "model": { "type": "string" }
                },
                "required": ["prompt"]
            }
        }));
    }

    tools
}

fn text_ok(s: String) -> Value {
    json!({ "content": [{ "type": "text", "text": s }] })
}

fn text_err(s: String) -> Value {
    json!({ "isError": true, "content": [{ "type": "text", "text": s }] })
}

fn handle_tool_call(
    orch_home: &Path,
    name: &str,
    args: &Value,
    agy_bin: Option<&Path>,
    codex_bin: Option<&Path>,
) -> Value {
    match name {
        "orch_bootstrap_context" => {
            let include_protocol = args.get("include_protocol").and_then(|v| v.as_bool()).unwrap_or(false);
            let profile = fs::read_to_string(orch_home.join("memory/profile.md")).unwrap_or_default();
            let habits = fs::read_to_string(orch_home.join("memory/habits.md")).unwrap_or_default();
            let mut out = format!(
                "=== PERSONAL ORCHESTRATOR HOME: {} ===\nEngines: antigravity={}, codex={}\n\n{}\n\n{}",
                orch_home.display(),
                if agy_bin.is_some() { "direct-cli" } else { "unavailable" },
                if codex_bin.is_some() { "direct-cli" } else { "unavailable" },
                profile.trim(),
                habits.trim()
            );
            if include_protocol {
                if let Ok(proto) = fs::read_to_string(orch_home.join("core/PROTOCOL.md")) {
                    out.push_str("\n\n");
                    out.push_str(proto.trim());
                }
            }
            text_ok(out)
        }
        "orch_memory_search" => {
            let kw = args.get("keyword").and_then(|v| v.as_str()).unwrap_or("").to_lowercase();
            let mut hits = Vec::new();
            for rel in ["memory/profile.md", "memory/habits.md", "memory/decisions.jsonl"] {
                if let Ok(txt) = fs::read_to_string(orch_home.join(rel)) {
                    for (idx, line) in txt.lines().enumerate() {
                        if line.to_lowercase().contains(&kw) {
                            hits.push(format!("{}:{}: {}", rel, idx + 1, line));
                        }
                    }
                }
            }
            if hits.is_empty() {
                text_ok(format!("No matches for '{}'", kw))
            } else {
                text_ok(hits.join("\n"))
            }
        }
        "orch_memory_add_habit" => {
            let cat = args.get("category").and_then(|v| v.as_str()).unwrap_or("编排与调度").trim();
            let text = args.get("text").and_then(|v| v.as_str()).unwrap_or("").trim();
            let reason = args.get("reason").and_then(|v| v.as_str()).unwrap_or("日常互动沉淀").trim();
            if text.is_empty() {
                return text_err("text cannot be empty".to_string());
            }
            let habits_path = orch_home.join("memory/habits.md");
            let content = fs::read_to_string(&habits_path).unwrap_or_else(|_| "# User Habits\n".to_string());
            if content.contains(text) {
                return text_ok(format!("Habit already exists: {}", text));
            }
            let today = Local::now().format("%Y-%m-%d").to_string();
            let entry = format!("- [{}] {}", today, text);
            let header = format!("## {}", cat);
            let lines: Vec<String> = content.lines().map(|l| l.to_string()).collect();
            let mut inserted = false;
            let mut out: Vec<String> = Vec::new();
            let mut i = 0;
            while i < lines.len() {
                out.push(lines[i].clone());
                if lines[i].trim() == header {
                    i += 1;
                    while i < lines.len() && !lines[i].starts_with("## ") {
                        out.push(lines[i].clone());
                        i += 1;
                    }
                    while out.last().map(|l| l.trim().is_empty()).unwrap_or(false) {
                        out.pop();
                    }
                    out.push(entry.clone());
                    if i < lines.len() {
                        out.push(String::new());
                    }
                    inserted = true;
                    continue;
                }
                i += 1;
            }
            if !inserted {
                if !out.last().map(|l| l.trim().is_empty()).unwrap_or(true) {
                    out.push(String::new());
                }
                out.push(header);
                out.push(entry);
            }
            if let Err(e) = fs::write(&habits_path, out.join("\n") + "\n") {
                return text_err(e.to_string());
            }
            append_changelog(orch_home, "habit", &format!("[{}] {}", cat, text), reason);
            text_ok(format!("Added habit under '{}': {}", cat, text))
        }
        "orch_memory_log_decision" => {
            let domain = args.get("domain").and_then(|v| v.as_str()).unwrap_or("general").trim();
            let rule = args.get("rule").and_then(|v| v.as_str()).unwrap_or("").trim();
            let trigger = args.get("trigger").and_then(|v| v.as_str()).unwrap_or("").trim();
            let conf = args.get("confidence").and_then(|v| v.as_str()).unwrap_or("high");
            let rec = json!({
                "ts": Local::now().to_rfc3339(),
                "domain": domain,
                "trigger": trigger,
                "rule": rule,
                "confidence": conf
            });
            let path = orch_home.join("memory/decisions.jsonl");
            match OpenOptions::new().create(true).append(true).open(&path) {
                Ok(mut f) => {
                    let _ = writeln!(f, "{}", rec);
                    append_changelog(orch_home, "decision", &format!("[{}] {}", domain, rule), trigger);
                    text_ok(format!("Logged decision in '{}': {}", domain, rule))
                }
                Err(e) => text_err(e.to_string()),
            }
        }
        "orch_health" => {
            let profile_lines = fs::read_to_string(orch_home.join("memory/profile.md"))
                .map(|s| s.lines().count())
                .unwrap_or(0);
            let habit_items = fs::read_to_string(orch_home.join("memory/habits.md"))
                .map(|s| s.lines().filter(|l| l.trim_start().starts_with("- ")).count())
                .unwrap_or(0);
            let info = json!({
                "orchestrator_home": orch_home.to_string_lossy(),
                "runtime": "orch-roam-native-rust",
                "engines": {
                    "antigravity": if agy_bin.is_some() { "direct-cli" } else { "unavailable" },
                    "codex": if codex_bin.is_some() { "direct-cli" } else { "unavailable" }
                },
                "memory": { "profile_lines": profile_lines, "habit_items": habit_items }
            });
            text_ok(serde_json::to_string_pretty(&info).unwrap_or_default())
        }
        "orch_agy_list_models" => match agy_bin {
            Some(bin) => run_cli_tool(bin, &["models"]),
            None => text_err("agy not installed on this computer".to_string()),
        },
        "orch_agy_run" => match agy_bin {
            Some(bin) => {
                let prompt = args.get("prompt").and_then(|v| v.as_str()).unwrap_or("");
                let mut cmd_args = vec!["--print", "--disable-slash-commands"];
                let model_owned = args.get("model").and_then(|v| v.as_str()).map(|s| s.to_string());
                if let Some(ref m) = model_owned {
                    cmd_args.push("--model");
                    cmd_args.push(m.as_str());
                }
                cmd_args.push(prompt);
                run_cli_tool(bin, &cmd_args)
            }
            None => text_err("agy not installed on this computer".to_string()),
        },
        "orch_codex_run" => match codex_bin {
            Some(bin) => {
                let prompt = args.get("prompt").and_then(|v| v.as_str()).unwrap_or("");
                let cwd = args
                    .get("cwd")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| orch_home.to_string_lossy().to_string());
                let sandbox = args.get("sandbox").and_then(|v| v.as_str()).unwrap_or("read-only");
                let mut cmd_args = vec!["exec", "--sandbox", sandbox, "--skip-git-repo-check", "-C", &cwd];
                let model_owned = args.get("model").and_then(|v| v.as_str()).map(|s| s.to_string());
                if let Some(ref m) = model_owned {
                    cmd_args.push("--model");
                    cmd_args.push(m.as_str());
                }
                cmd_args.push(prompt);
                run_cli_tool(bin, &cmd_args)
            }
            None => text_err("codex not installed on this computer".to_string()),
        },
        _ => text_err(format!("Unknown tool: {}", name)),
    }
}

fn append_changelog(orch_home: &Path, kind: &str, summary: &str, trigger: &str) {
    let today = Local::now().format("%Y-%m-%d").to_string();
    let line = format!(
        "| {} | {} | {} | {} |\n",
        today,
        kind,
        summary.replace('|', "/"),
        trigger.replace('|', "/")
    );
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(orch_home.join("evolution/changelog.md")) {
        let _ = f.write_all(line.as_bytes());
    }
}

fn run_cli_tool(bin: &Path, args: &[&str]) -> Value {
    match Command::new(bin).args(args).output() {
        Ok(o) => {
            let stdout = String::from_utf8_lossy(&o.stdout).trim().to_string();
            let stderr = String::from_utf8_lossy(&o.stderr).trim().to_string();
            let body = if !stdout.is_empty() { stdout } else { stderr };
            if o.status.success() {
                text_ok(body)
            } else {
                text_err(format!("exit={:?}\n{}", o.status.code(), body))
            }
        }
        Err(e) => text_err(e.to_string()),
    }
}
