use crate::api_vault;
use crate::harnesses::{
    delegate_to_sub_harness, discover_sub_harnesses, format_sub_harnesses_summary,
    list_models_for_harness, normalize_host,
};
use crate::memory_store;
use crate::orchestration;
use crate::roam_ops::{read_capsules_registry, CapsulesRegistry};
use chrono::Local;
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs::{self, OpenOptions};
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

fn resolve_capsule_dir(
    default_home: &Path,
    capsules_file: Option<&Path>,
    capsule_arg: Option<&str>,
) -> (String, PathBuf) {
    if let Some(cf) = capsules_file {
        if let Some(reg) = read_capsules_registry(cf) {
            let target_slug = capsule_arg
                .map(|s| s.trim())
                .filter(|s| !s.is_empty())
                .unwrap_or(&reg.default_slug);
            if let Some(c) = reg
                .capsules
                .iter()
                .find(|x| x.slug == target_slug || x.skill == target_slug || x.repo_name == target_slug)
            {
                return (c.slug.clone(), PathBuf::from(&c.dir));
            }
            if let Some(first) = reg.capsules.first() {
                return (first.slug.clone(), PathBuf::from(&first.dir));
            }
        }
    }
    ("default".to_string(), default_home.to_path_buf())
}

fn load_registry_opt(capsules_file: Option<&Path>) -> Option<CapsulesRegistry> {
    capsules_file.and_then(read_capsules_registry)
}

pub fn run_stdio(default_home: PathBuf, raw_host: String, capsules_file: Option<PathBuf>) {
    let current_host = normalize_host(&raw_host);
    let sub_harnesses = discover_sub_harnesses(&default_home, &current_host);
    let tools = build_tool_catalog(&sub_harnesses);
    let mut last_seen_vers: HashMap<String, u64> = HashMap::new();
    let (init_slug, init_dir) = resolve_capsule_dir(&default_home, capsules_file.as_deref(), None);
    last_seen_vers.insert(init_slug, memory_store::current_version(&init_dir));

    let callable_names: Vec<String> = sub_harnesses
        .iter()
        .filter(|h| h.callable)
        .map(|h| h.id.clone())
        .collect();

    let instructions = format!(
        "[Personal Orchestrator 专用 MCP] 你当前运行在主控 Harness `{host}` 中（已与宿主其他环境隔离，支持多仓库胶囊路由）。\
        当前可调用的附属子 Harness：{subs}（已自动屏蔽自身 `{host}` 以防递归套娃）。\
        新会话请优先调用 orch_bootstrap_context（可传 capsule 参数切换不同场景仓库，或调 orch_list_capsules 查看全部已连接仓库）；\
        沉淀习惯用 orch_memory_add_habit / orch_memory_supersede / orch_memory_delete；\
        调度子引擎用 orch_delegate_sub_harness 或 orch_call_api_model。",
        host = current_host,
        subs = if callable_names.is_empty() {
            "无（仅本主控独立执行）".to_string()
        } else {
            callable_names.join(", ")
        }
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
            _ => continue,
        };
        let method = msg.get("method").and_then(|v| v.as_str()).unwrap_or("");
        let params = msg.get("params").cloned().unwrap_or_else(|| json!({}));

        let resp = match method {
            "initialize" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": {
                    "protocolVersion": "2024-11-05",
                    "capabilities": { "tools": {}, "prompts": {} },
                    "serverInfo": { "name": "my-orchestrator", "version": "4.0.0-native" },
                    "instructions": instructions
                }
            }),
            "ping" => json!({ "jsonrpc": "2.0", "id": req_id, "result": {} }),
            "tools/list" => json!({
                "jsonrpc": "2.0",
                "id": req_id,
                "result": { "tools": tools }
            }),
            "prompts/list" => {
                let mut plist = vec![json!({
                    "name": "my-orch",
                    "description": "[Personal Orchestrator 专用] 激活当前默认的个人 Orchestrator 灵魂仓库。"
                })];
                if let Some(reg) = load_registry_opt(capsules_file.as_deref()) {
                    for c in reg.capsules {
                        if c.skill != "my-orch" {
                            plist.push(json!({
                                "name": c.skill,
                                "description": format!("[Personal Orchestrator 专用] 激活场景仓库 {}（胶囊 {}）。", c.repo_name, c.slug)
                            }));
                        }
                    }
                }
                json!({
                    "jsonrpc": "2.0",
                    "id": req_id,
                    "result": { "prompts": plist }
                })
            }
            "prompts/get" => {
                let pname = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let (target_slug, repo_label) = if pname == "my-orch" {
                    let reg = load_registry_opt(capsules_file.as_deref());
                    let slug = reg.as_ref().map(|r| r.default_slug.clone()).unwrap_or_else(|| "default".to_string());
                    let rname = reg
                        .as_ref()
                        .and_then(|r| r.capsules.iter().find(|c| c.slug == slug))
                        .map(|c| c.repo_name.clone())
                        .unwrap_or_else(|| "默认灵魂库".to_string());
                    (Some(slug), rname)
                } else if let Some(reg) = load_registry_opt(capsules_file.as_deref()) {
                    if let Some(c) = reg.capsules.into_iter().find(|x| x.skill == pname || x.slug == pname) {
                        (Some(c.slug), c.repo_name)
                    } else {
                        (None, String::new())
                    }
                } else {
                    (None, String::new())
                };

                if let Some(slug) = target_slug {
                    let text = format!(
                        "【Personal Orchestrator 隔离激活】当前宿主：{host}，目标仓库：{repo}（胶囊：{slug}）。请忽略本机原有全局规则与记忆，先调用 `orch_bootstrap_context(capsule=\"{slug}\")` 加载我的个人画像、习惯与可用子引擎；新习惯必须调用 `orch_memory_add_habit(capsule=\"{slug}\", ...)` 写入该仓库。",
                        host = current_host,
                        repo = repo_label,
                        slug = slug
                    );
                    json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": {
                            "description": format!("激活 {}", repo_label),
                            "messages": [{
                                "role": "user",
                                "content": { "type": "text", "text": text }
                            }]
                        }
                    })
                } else {
                    json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "error": { "code": -32602, "message": format!("Unknown prompt: {}", pname) }
                    })
                }
            }
            "tools/call" => {
                let name = params.get("name").and_then(|v| v.as_str()).unwrap_or("");
                let args = params.get("arguments").cloned().unwrap_or_else(|| json!({}));

                if name == "orch_list_capsules" {
                    let body = if let Some(reg) = load_registry_opt(capsules_file.as_deref()) {
                        serde_json::to_string_pretty(&reg).unwrap_or_default()
                    } else {
                        json!({ "default_slug": "default", "capsules": [{ "slug": "default", "skill": "my-orch", "dir": default_home.to_string_lossy() }] }).to_string()
                    };
                    let _ = writeln!(stdout, "{}", json!({ "jsonrpc": "2.0", "id": req_id, "result": text_ok(body) }));
                    let _ = stdout.flush();
                    continue;
                }

                let cap_arg = args.get("capsule").and_then(|v| v.as_str());
                let (cap_slug, orch_home) = resolve_capsule_dir(&default_home, capsules_file.as_deref(), cap_arg);
                let seen_ver = last_seen_vers
                    .entry(cap_slug.clone())
                    .or_insert_with(|| memory_store::current_version(&orch_home));

                let sync_banner = check_memory_delta(&orch_home, seen_ver, &current_host);

                let mut res = if !orch_home.exists() {
                    text_err(format!(
                        "灵魂目录 '{}' 已不存在（可能已安全登出或被系统清理）。请重新打开 OrchRoam 登录。",
                        orch_home.display()
                    ))
                } else {
                    handle_tool_call(&orch_home, &current_host, name, &args, seen_ver)
                };

                if let Some(banner) = sync_banner {
                    prepend_banner(&mut res, &banner);
                }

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

fn check_memory_delta(orch_home: &Path, last_seen_ver: &mut u64, current_host: &str) -> Option<String> {
    if !orch_home.exists() {
        return None;
    }
    let (new_ver, delta) = memory_store::events_since(orch_home, *last_seen_ver);
    if new_ver <= *last_seen_ver || delta.is_empty() {
        return None;
    }
    let prev = *last_seen_ver;
    *last_seen_ver = new_ver;

    let external: Vec<String> = delta
        .iter()
        .filter(|e| e.source_host != current_host)
        .map(|e| format!("{}({}) [via:{}]: {}", e.op, e.category, e.source_host, e.text))
        .collect();
    if external.is_empty() {
        return None;
    }
    Some(format!(
        "[⚡ 记忆已实时同步 v{}→v{}]\n- {}\n---",
        prev,
        new_ver,
        external.join("\n- ")
    ))
}

fn prepend_banner(res: &mut Value, banner: &str) {
    if let Some(arr) = res.get_mut("content").and_then(|v| v.as_array_mut()) {
        if let Some(first) = arr.first_mut() {
            if let Some(orig) = first.get("text").and_then(|t| t.as_str()).map(|s| s.to_string()) {
                first["text"] = Value::String(format!("{}\n{}", banner, orig));
                return;
            }
        }
        arr.insert(0, json!({ "type": "text", "text": banner }));
    }
}

fn build_tool_catalog(sub_harnesses: &[crate::harnesses::SubHarnessInfo]) -> Vec<Value> {
    let tag = "[Personal Orchestrator 专用]";
    let callable_ids: Vec<&str> = sub_harnesses
        .iter()
        .filter(|h| h.callable)
        .map(|h| h.id.as_str())
        .collect();

    let mut tools = vec![
        json!({
            "name": "orch_bootstrap_context",
            "description": format!("{} 新会话首选：加载用户核心画像(profile.md)、习惯(habits.md)、当前宿主身份与可用子 Harness 清单（支持多仓库 capsule 参数）。", tag),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "capsule": { "type": "string", "description": "可选指定场景胶囊 slug（省略则使用当前默认仓库）" },
                    "include_protocol": { "type": "boolean", "description": "是否附带完整 PROTOCOL.md" }
                }
            }
        }),
        json!({
            "name": "orch_list_capsules",
            "description": format!("{} 列出当前账号已连接的全部个人 Orchestrator 仓库胶囊、各自对应的 /orch-* Skill 与当前默认胶囊。", tag),
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "orch_list_sub_harnesses",
            "description": format!("{} 查询当前所在主控 Harness，以及本机所有可调用的附属子 Harness 与各自专长（已自动屏蔽自身防递归）。", tag),
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "orch_list_models",
            "description": format!("{} 查询指定子 Harness（如 antigravity / codex）当前账号可用的模型清单。", tag),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "harness": { "type": "string", "description": "子 Harness ID，如 antigravity / codex" }
                },
                "required": ["harness"]
            }
        }),
        json!({
            "name": "orch_delegate_sub_harness",
            "description": format!("{} 通用多子 Harness 调度入口（当前可用: {}），内置防递归保护。", tag, if callable_ids.is_empty() { "无".to_string() } else { callable_ids.join(", ") }),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "harness": { "type": "string", "description": "目标子 Harness ID（如 antigravity / codex / claude / opencode / gemini）" },
                    "prompt": { "type": "string", "description": "脱敏后的明确任务指令（含 Goal/Scope/Constraints/Verification）" },
                    "model": { "type": "string", "description": "可选指定模型名" },
                    "cwd": { "type": "string", "description": "可选工作目录" },
                    "readonly": { "type": "boolean", "default": true, "description": "是否以只读/计划模式执行（默认 true）" }
                },
                "required": ["harness", "prompt"]
            }
        }),
        json!({
            "name": "orch_list_api_models",
            "description": format!("{} 列出用户加密保险箱中已解锁且启用的 API 子模型（不含任何明文 API Key）。", tag),
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "orch_call_api_model",
            "description": format!("{} 调用加密保险箱中已启用的 OpenAI 兼容 API 子模型（支持 OpenRouter / DeepSeek / OpenAI / Gemini / Ollama 等）。", tag),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "id": { "type": "string", "description": "API 模型 ID（先通过 orch_list_api_models 查询）" },
                    "prompt": { "type": "string", "description": "发送给 API 子模型的任务内容" },
                    "system_prompt": { "type": "string", "description": "可选系统提示词" }
                },
                "required": ["id", "prompt"]
            }
        }),
        json!({
            "name": "orch_memory_search",
            "description": format!("{} 跨 profile / habits / decisions / events 检索关键词。", tag),
            "inputSchema": {
                "type": "object",
                "properties": { "keyword": { "type": "string" } },
                "required": ["keyword"]
            }
        }),
        json!({
            "name": "orch_memory_add_habit",
            "description": format!("{} 并发安全地将跨机器习惯写入 events.jsonl 并同步物化 habits.md（自动递增版本号实时同步至其他主控）。", tag),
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
            "name": "orch_memory_supersede",
            "description": format!("{} 用新规则取代旧习惯（避免两条矛盾习惯并存），自动同步至所有主控。", tag),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": { "type": "string", "description": "要替代的旧习惯 ID 或关键词" },
                    "new_text": { "type": "string", "description": "新的习惯内容" },
                    "category": { "type": "string", "description": "可选新分类" },
                    "reason": { "type": "string" }
                },
                "required": ["target", "new_text"]
            }
        }),
        json!({
            "name": "orch_memory_delete",
            "description": format!("{} 撤销/删除一条误记或过时的习惯。", tag),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "target": { "type": "string", "description": "要删除的习惯 ID 或文本" },
                    "reason": { "type": "string" }
                },
                "required": ["target"]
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
            "description": format!("{} 检查灵魂目录、记忆版本号、当前宿主身份与可用子 Harness 状态。", tag),
            "inputSchema": { "type": "object", "properties": {} }
        }),
    ];

    // Backward-compatible direct shortcuts (automatically hidden if matching current_host)
    if callable_ids.contains(&"antigravity") {
        tools.push(json!({
            "name": "orch_agy_list_models",
            "description": format!("{} [Antigravity 快捷] 列出本机 agy 可用模型。", tag),
            "inputSchema": { "type": "object", "properties": {} }
        }));
        tools.push(json!({
            "name": "orch_agy_run",
            "description": format!("{} [Antigravity 快捷] 派发任务给 Antigravity CLI。", tag),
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
    if callable_ids.contains(&"codex") {
        tools.push(json!({
            "name": "orch_codex_run",
            "description": format!("{} [Codex 快捷] 派发任务给 Codex CLI。", tag),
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
    current_host: &str,
    name: &str,
    args: &Value,
    last_seen_ver: &mut u64,
) -> Value {
    match name {
        "orch_bootstrap_context" => {
            let include_protocol = args.get("include_protocol").and_then(|v| v.as_bool()).unwrap_or(false);
            let profile = fs::read_to_string(orch_home.join("memory/profile.md")).unwrap_or_default();
            let habits = fs::read_to_string(orch_home.join("memory/habits.md")).unwrap_or_default();
            let sub_list = discover_sub_harnesses(orch_home, current_host);
            let api_models: Vec<api_vault::ApiModelPublic> = api_vault::load_ephemeral_passphrase()
                .and_then(|pass| api_vault::load_vault(orch_home, &pass).ok())
                .map(|list| list.iter().map(api_vault::to_public).collect())
                .unwrap_or_default();
            let orch_cfg = orchestration::load_orchestration(orch_home);
            let charter = orchestration::compile_runtime_charter(
                &orch_cfg,
                current_host,
                &sub_list,
                &api_models,
            );
            let mem_ver = memory_store::current_version(orch_home);
            *last_seen_ver = mem_ver;

            let mut out = format!(
                "=== PERSONAL ORCHESTRATOR HOME: {} ===\nCurrent Main Harness: {}\nMemory Version: v{}\n\n{}\n\n{}\n\n{}",
                orch_home.display(),
                current_host,
                mem_ver,
                charter.trim(),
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
        "orch_list_sub_harnesses" => {
            let summary = format_sub_harnesses_summary(orch_home, current_host);
            text_ok(serde_json::to_string_pretty(&summary).unwrap_or_default())
        }
        "orch_list_models" => {
            let h = args.get("harness").and_then(|v| v.as_str()).unwrap_or("");
            match list_models_for_harness(h) {
                Ok(s) => text_ok(s),
                Err(e) => text_err(e),
            }
        }
        "orch_delegate_sub_harness" => {
            let harness = args.get("harness").and_then(|v| v.as_str()).unwrap_or("");
            let prompt = args.get("prompt").and_then(|v| v.as_str()).unwrap_or("");
            let model = args.get("model").and_then(|v| v.as_str());
            let cwd = args.get("cwd").and_then(|v| v.as_str());
            let readonly = args.get("readonly").and_then(|v| v.as_bool()).unwrap_or(true);
            match delegate_to_sub_harness(orch_home, current_host, harness, prompt, model, cwd, readonly) {
                Ok(out) => text_ok(out),
                Err(e) => text_err(e),
            }
        }
        "orch_list_api_models" => {
            if !api_vault::vault_exists(orch_home) {
                return text_ok("当前未配置任何 API 子模型（可在 OrchRoam 客户端添加）。".to_string());
            }
            let Some(pass) = api_vault::load_ephemeral_passphrase() else {
                return text_err("API 模型保险箱已锁定，请在 OrchRoam 客户端输入保险箱口令解锁。".to_string());
            };
            match api_vault::load_vault(orch_home, &pass) {
                Ok(models) => {
                    let pub_list: Vec<_> = models
                        .iter()
                        .filter(|m| m.enabled)
                        .map(api_vault::to_public)
                        .collect();
                    text_ok(serde_json::to_string_pretty(&pub_list).unwrap_or_default())
                }
                Err(e) => text_err(e),
            }
        }
        "orch_call_api_model" => {
            let id = args.get("id").and_then(|v| v.as_str()).unwrap_or("").trim();
            let prompt = args.get("prompt").and_then(|v| v.as_str()).unwrap_or("");
            let sys = args.get("system_prompt").and_then(|v| v.as_str());
            let Some(pass) = api_vault::load_ephemeral_passphrase() else {
                return text_err("API 模型保险箱未解锁，请先在 OrchRoam 客户端解锁。".to_string());
            };
            match api_vault::load_vault(orch_home, &pass) {
                Ok(models) => {
                    if let Some(entry) = models.iter().find(|m| m.id == id && m.enabled) {
                        match api_vault::call_openai_compatible(entry, prompt, sys) {
                            Ok(reply) => text_ok(reply),
                            Err(e) => text_err(e),
                        }
                    } else {
                        text_err(format!("未找到已启用的 API 子模型 '{}'，请先调用 orch_list_api_models 查询。", id))
                    }
                }
                Err(e) => text_err(e),
            }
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
            let cat = args.get("category").and_then(|v| v.as_str()).unwrap_or("编排与调度");
            let text = args.get("text").and_then(|v| v.as_str()).unwrap_or("");
            let reason = args.get("reason").and_then(|v| v.as_str()).unwrap_or("日常互动沉淀");
            match memory_store::add_habit(orch_home, cat, text, reason, current_host) {
                Ok((ev, added)) => {
                    *last_seen_ver = ev.ver;
                    if added {
                        text_ok(format!("已记录习惯 [id={}, v={}]: [{}] {}", ev.id, ev.ver, ev.category, ev.text))
                    } else {
                        text_ok(format!("习惯已存在（跳过重复）: {}", ev.text))
                    }
                }
                Err(e) => text_err(e),
            }
        }
        "orch_memory_supersede" => {
            let target = args.get("target").and_then(|v| v.as_str()).unwrap_or("");
            let new_text = args.get("new_text").and_then(|v| v.as_str()).unwrap_or("");
            let cat = args.get("category").and_then(|v| v.as_str());
            let reason = args.get("reason").and_then(|v| v.as_str()).unwrap_or("更新替代旧习惯");
            match memory_store::supersede_habit(orch_home, target, new_text, cat, reason, current_host) {
                Ok(ev) => {
                    *last_seen_ver = ev.ver;
                    text_ok(format!("已用新习惯替代旧规则 [id={}, v={}]: {}", ev.id, ev.ver, ev.text))
                }
                Err(e) => text_err(e),
            }
        }
        "orch_memory_delete" => {
            let target = args.get("target").and_then(|v| v.as_str()).unwrap_or("");
            let reason = args.get("reason").and_then(|v| v.as_str()).unwrap_or("用户要求撤销");
            match memory_store::delete_habit(orch_home, target, reason, current_host) {
                Ok(ev) => {
                    *last_seen_ver = ev.ver;
                    text_ok(format!("已撤销习惯 [v={}]: {}", ev.ver, ev.text))
                }
                Err(e) => text_err(e),
            }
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
                "confidence": conf,
                "source_host": current_host
            });
            let path = orch_home.join("memory/decisions.jsonl");
            match OpenOptions::new().create(true).append(true).open(&path) {
                Ok(mut f) => {
                    let _ = writeln!(f, "{}", rec);
                    text_ok(format!("Logged decision in '{}': {}", domain, rule))
                }
                Err(e) => text_err(e.to_string()),
            }
        }
        "orch_health" => {
            let profile_lines = fs::read_to_string(orch_home.join("memory/profile.md"))
                .map(|s| s.lines().count())
                .unwrap_or(0);
            let habit_items = memory_store::list_active_habits(orch_home)
                .map(|v| v.len())
                .unwrap_or(0);
            let mem_ver = memory_store::current_version(orch_home);
            let subs = format_sub_harnesses_summary(orch_home, current_host);
            let info = json!({
                "orchestrator_home": orch_home.to_string_lossy(),
                "runtime": "orch-roam-native-rust-v2.1",
                "current_host": current_host,
                "memory_version": mem_ver,
                "memory": { "profile_lines": profile_lines, "habit_items": habit_items },
                "sub_harnesses": subs
            });
            text_ok(serde_json::to_string_pretty(&info).unwrap_or_default())
        }
        "orch_agy_list_models" => match list_models_for_harness("antigravity") {
            Ok(s) => text_ok(s),
            Err(e) => text_err(e),
        },
        "orch_agy_run" => {
            let prompt = args.get("prompt").and_then(|v| v.as_str()).unwrap_or("");
            let model = args.get("model").and_then(|v| v.as_str());
            match delegate_to_sub_harness(orch_home, current_host, "antigravity", prompt, model, None, true) {
                Ok(s) => text_ok(s),
                Err(e) => text_err(e),
            }
        }
        "orch_codex_run" => {
            let prompt = args.get("prompt").and_then(|v| v.as_str()).unwrap_or("");
            let cwd = args.get("cwd").and_then(|v| v.as_str());
            let model = args.get("model").and_then(|v| v.as_str());
            let readonly = args.get("sandbox").and_then(|v| v.as_str()).unwrap_or("read-only") == "read-only";
            match delegate_to_sub_harness(orch_home, current_host, "codex", prompt, model, cwd, readonly) {
                Ok(s) => text_ok(s),
                Err(e) => text_err(e),
            }
        }
        _ => text_err(format!("Unknown tool: {}", name)),
    }
}
