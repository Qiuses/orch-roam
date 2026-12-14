use crate::api_vault;
use crate::extensions;
use crate::harnesses::{
    delegate_to_sub_harness, discover_sub_harnesses, format_sub_harnesses_summary,
    list_models_for_harness, normalize_host,
};
use crate::jobs;
use crate::memory_store;
use crate::orchestration;
use crate::roam_ops::{read_capsules_registry, CapsulesRegistry, SKILL_ALL_NAME, SKILL_NAME};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::io::{self, BufRead, Write};
use std::path::{Path, PathBuf};

fn resolve_capsule_dir(
    default_home: &Path,
    registry: Option<&CapsulesRegistry>,
    registered: bool,
    capsule_arg: Option<&str>,
) -> Option<(String, PathBuf)> {
    let requested = capsule_arg.map(str::trim).filter(|s| !s.is_empty());
    if !registered {
        return requested.is_none_or(|name| name == "default")
            .then(|| ("default".to_string(), default_home.to_path_buf()));
    }
    let reg = registry?;
    let key = requested.unwrap_or(&reg.default_slug);
    let mut hits = reg.capsules.iter().filter(|c| {
        c.slug == key || (requested.is_some() && (c.skill == key || c.repo_name == key))
    });
    let c = hits.next()?;
    if hits.next().is_some() { return None; }
    Some((c.slug.clone(), PathBuf::from(&c.dir)))
}

fn load_registry_opt(capsules_file: Option<&Path>) -> Option<CapsulesRegistry> {
    capsules_file.and_then(|path| {
        // Configurations installed before 5.2.5 can still name the old temporary path.
        if path == crate::roam_ops::legacy_root().join("capsules.json") {
            read_capsules_registry(&crate::roam_ops::capsules_file_path())
        } else { read_capsules_registry(path) }
    })
}

pub fn run_stdio(default_home: PathBuf, raw_host: String, capsules_file: Option<PathBuf>) {
    let current_host = normalize_host(&raw_host);
    let sub_harnesses = discover_sub_harnesses(&default_home, &current_host);
    let tools = build_tool_catalog(&sub_harnesses);
    let mut last_seen_vers: HashMap<String, u64> = HashMap::new();
    if let Some((slug, dir)) = resolve_capsule_dir(&default_home,
        load_registry_opt(capsules_file.as_deref()).as_ref(), capsules_file.is_some(), None) {
        last_seen_vers.insert(slug, memory_store::current_version(&dir));
    }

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
        日常短任务由主控处理。用户点名引擎时尊重其选择。纯文本独立意见可在用户允许传输时用 orch_call_api_model。\
        读仓库或独立检查优先 orch_job_spawn(target, prompt)，记录返回的 id 并用 orch_job_status 取回结果。\
        仅需要立即等待时用 orch_delegate_sub_harness。互不依赖的步骤可用 orch_flow_run 并行，写入时启用隔离。",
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
                    "serverInfo": { "name": "my-orchestrator", "version": env!("CARGO_PKG_VERSION") },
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
                let mut plist = vec![
                    json!({
                        "name": SKILL_NAME,
                        "description": "[OrchRoam] 仅激活当前核心身份库（最轻量纯净对话）。"
                    }),
                    json!({
                        "name": SKILL_ALL_NAME,
                        "description": "[OrchRoam] 激活当前核心身份 + 全部已开启的场景工作区（支持跨库只读检索）。"
                    }),
                    json!({
                        "name": "orch-flow",
                        "description": "[OrchRoam] 启动多模型异步协作流水线并在委派看板实时追踪。"
                    }),
                ];
                if let Some(reg) = load_registry_opt(capsules_file.as_deref()) {
                    for c in reg.capsules {
                        if c.skill != SKILL_NAME && c.skill != SKILL_ALL_NAME {
                            plist.push(json!({
                                "name": c.skill,
                                "description": format!("[OrchRoam] 激活核心身份 + 聚焦场景工作区 {}（胶囊 {}）。", c.repo_name, c.slug)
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
                let reg_opt = load_registry_opt(capsules_file.as_deref());
                let prompt_text = if pname == SKILL_NAME || pname == "my-orch" {
                    Some(format!(
                        "【OrchRoam 仅核心身份】当前宿主：{}。请调用 `orch_bootstrap_context(mode=\"core\")` 加载核心身份画像与习惯。",
                        current_host
                    ))
                } else if pname == SKILL_ALL_NAME {
                    Some(format!(
                        "【OrchRoam 核心身份 + 全部已开启工作区】当前宿主：{}。请调用 `orch_bootstrap_context(mode=\"all\")` 加载核心身份与全部已开启工作区索引，聊到任意场景时按需调用 `orch_memory_search(scope=\"all\")` 跨库检索。",
                        current_host
                    ))
                } else if pname == "orch-flow" {
                    Some(format!(
                        "【OrchRoam 跨宿主异步工作流】当前宿主：{}。请先调用 `orch_bootstrap_context` 查看可用子引擎与 workflow_templates，再通过 `orch_flow_run` 并行派发互不依赖的步骤。",
                        current_host
                    ))
                } else if let Some(ref reg) = reg_opt {
                    reg.capsules
                        .iter()
                        .find(|x| x.skill == pname || x.slug == pname)
                        .map(|c| {
                            format!(
                                "【OrchRoam 单场景聚焦】当前宿主：{}，目标仓库：{}（胶囊：{}）。请调用 `orch_bootstrap_context(mode=\"workspace\", capsule=\"{}\")` 加载核心身份与本场景工作区记忆。",
                                current_host, c.repo_name, c.slug, c.slug
                            )
                        })
                } else {
                    None
                };

                if let Some(text) = prompt_text {
                    json!({
                        "jsonrpc": "2.0",
                        "id": req_id,
                        "result": {
                            "description": format!("激活 {}", pname),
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
                        json!({ "default_slug": "default", "capsules": [{ "slug": "default", "skill": SKILL_NAME, "dir": default_home.to_string_lossy() }] }).to_string()
                    };
                    let _ = writeln!(stdout, "{}", json!({ "jsonrpc": "2.0", "id": req_id, "result": text_ok(body) }));
                    let _ = stdout.flush();
                    continue;
                }

                let reg_opt = load_registry_opt(capsules_file.as_deref());
                let cap_arg = args.get("capsule").and_then(|v| v.as_str());
                let Some((cap_slug, orch_home)) = resolve_capsule_dir(
                    &default_home, reg_opt.as_ref(), capsules_file.is_some(), cap_arg
                ) else {
                    let err = text_err("目标仓库不存在或不唯一，请重新列出已挂载仓库".into());
                    let _ = writeln!(stdout, "{}", json!({"jsonrpc":"2.0","id":req_id,"result":err}));
                    let _ = stdout.flush();
                    continue;
                };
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
                    handle_tool_call(
                        &orch_home,
                        &cap_slug,
                        reg_opt.as_ref(),
                        &current_host,
                        name,
                        &args,
                        seen_ver,
                    )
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
    jobs::drain_workers();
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
                    "mode": { "type": "string", "enum": ["core", "workspace", "all"], "description": "仅核心身份、指定项目或核心身份加项目索引" },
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
            "description": format!("{} 同步等待子引擎完成，短任务尽量由主控完成，长任务优先 orch_job_spawn（当前可用: {}），内置防递归保护。", tag, if callable_ids.is_empty() { "无".to_string() } else { callable_ids.join(", ") }),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "harness": { "type": "string", "description": "目标子 Harness ID（如 antigravity / codex / claude / opencode / gemini）" },
                    "prompt": { "type": "string", "description": "脱敏后的明确任务指令（含 Goal/Scope/Constraints/Verification）" },
                    "quick": { "type": "boolean", "description": "仅在指定 Codex 只读轻量任务时可选，启用临时会话和 low 推理强度。默认关闭。" },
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
            "description": format!("{} 向 memory/decisions.jsonl 记录一条结构化决策与被否决方案（rejected 作为一等公民防 AI 重提）。", tag),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "domain": { "type": "string" },
                    "rule": { "type": "string", "description": "采纳的最终决策" },
                    "trigger": { "type": "string", "description": "决策理由与背景" },
                    "rejected": { "type": "array", "items": { "type": "string" }, "description": "已明确否决的备选方案与否决原因" },
                    "confidence": { "type": "string", "enum": ["high", "med", "low"] }
                },
                "required": ["domain", "rule", "trigger"]
            }
        }),
        json!({
            "name": "orch_capture_chat",
            "description": "仅按用户从工作台发来的接收指令，将本窗口用户与助手已公开的对话文字分批加入本机草稿。按顺序传原文，不含接收指令、提示配置、推理、工具输出、附件或密钥。不可从其它对话取材。返回已收条数和下一批位置，未上传。",
            "inputSchema": {
                "type":"object","additionalProperties":false,
                "properties":{
                    "capsule":{"type":"string","description":"接收指令中的仓库全名"},
                    "code":{"type":"string","description":"用户给出的接收码"},
                    "offset":{"type":"integer","minimum":0,"description":"首批为 0，此后用上次回执中的 offset。重试同一批沿用原值。"},
                    "messages":{"type":"array","minItems":1,"maxItems":512,"items":{
                        "type":"object","additionalProperties":false,
                        "properties":{"role":{"enum":["user","assistant"],"type":"string"},"text":{"type":"string"}},
                        "required":["role","text"]}}
                },"required":["capsule","code","offset","messages"]
            }
        }),
        json!({
            "name": "orch_archive_conversation",
            "description": format!("{} 仅在用户要求时归档其指定的可见对话文字。请先确认目标仓库，不含隐藏信息、工具日志或附件。只写本机工作副本，仍需在工作台同步。", tag),
            "inputSchema": {
                "type":"object",
                "properties":{
                    "capsule":{"type":"string","description":"明确指定已挂载的仓库全名或 slug"},
                    "content":{"type":"string","description":"用户指定的对话正文或标明是摘要的 Markdown 文本"}
                },
                "required":["capsule","content"]
            }
        }),
        json!({
            "name": "orch_memory_tree",
            "description": format!("{} OpenViking 风格白盒目录树：查看核心身份库与全部已启用项目工作区的文件结构与 L0 一句话摘要。", tag),
            "inputSchema": { "type": "object", "properties": {} }
        }),
        json!({
            "name": "orch_memory_read",
            "description": format!("{} 按需渐进读取指定仓库文档（level=L0 一句话 / L1 结构概览 / L2 完整原文），自动记录白盒检索轨迹。", tag),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "capsule": { "type": "string", "description": "可选仓库 slug，省略为当前仓库" },
                    "path": { "type": "string", "description": "相对路径，如 PROJECT.md / ROADMAP.md / memory/pitfalls.md" },
                    "level": { "type": "string", "enum": ["L0", "L1", "L2"], "default": "L2" }
                },
                "required": ["path"]
            }
        }),
        json!({
            "name": "orch_memory_recall",
            "description": format!("{} 按当前任务意图 1ms 本地混合召回最相关的 Top-K 记忆（过程记忆、被否决方案警告、踩坑录、习惯），不塞爆上下文。", tag),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "intent": { "type": "string", "description": "当前任务意图或关键词" },
                    "top_k": { "type": "integer", "default": 5 }
                },
                "required": ["intent"]
            }
        }),
        json!({
            "name": "orch_memory_add_procedure",
            "description": format!("{} 沉淀一条结构化「过程记忆（Procedure Memory）」：触发场景 → 有效步骤 → 必须跑的验证手段。", tag),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "title": { "type": "string" },
                    "trigger": { "type": "string" },
                    "steps": { "type": "array", "items": { "type": "string" } },
                    "verify": { "type": "string" },
                    "tags": { "type": "array", "items": { "type": "string" } }
                },
                "required": ["title", "trigger", "steps"]
            }
        }),
        json!({
            "name": "orch_propose_evolution",
            "description": format!("{} Harness2 风格自进化提议：将本次任务反思出的通用改进（scope=core）或领域改进（scope=workspace）送入人类待审进化队列。", tag),
            "inputSchema": {
                "type": "object",
                "properties": {
                    "scope": { "type": "string", "enum": ["core", "workspace"], "default": "workspace" },
                    "kind": { "type": "string", "enum": ["habit", "procedure", "decision", "pitfall"] },
                    "title": { "type": "string" },
                    "content": { "type": "string" },
                    "trigger": { "type": "string" },
                    "steps": { "type": "array", "items": { "type": "string" } },
                    "verify": { "type": "string" },
                    "rejected": { "type": "array", "items": { "type": "string" } },
                    "evidence": { "type": "string" }
                },
                "required": ["kind", "title", "content"]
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
                    "quick": { "type": "boolean", "description": "仅在指定 Codex 只读轻量任务时可选，启用临时会话和 low 推理强度。默认关闭。" },
                    "model": { "type": "string" }
                },
                "required": ["prompt"]
            }
        }));
    }

    tools.push(json!({
        "name": "orch_job_spawn",
        "description": format!("{} 后台异步派发子任务给指定子引擎或 API 模型（api:<id>），立即返回 id（查询时作为 job_id） 并在 OrchRoam 委派看板实时展示；支持 isolate_workspace=true 开启独立 git worktree 防冲突。", tag),
        "inputSchema": {
            "type": "object",
            "properties": {
                "target": { "type": "string", "description": "子引擎名（codex/antigravity/claude/opencode/workbuddy）或 api:<model_id>" },
                "prompt": { "type": "string" },
                "quick": { "type": "boolean", "description": "仅在指定 Codex 只读轻量任务时可选，启用临时会话和 low 推理强度。默认关闭。" },
                "model": { "type": "string" },
                "cwd": { "type": "string" },
                "readonly": { "type": "boolean" },
                "isolate_workspace": { "type": "boolean" },
                "role": { "type": "string" },
                "group_name": { "type": "string" }
            },
            "required": ["target", "prompt"]
        }
    }));
    tools.push(json!({
        "name": "orch_job_status",
        "description": format!("{} 查询指定异步委派任务的实时状态、耗时、输出与 diff 摘要。", tag),
        "inputSchema": {
            "type": "object",
            "properties": { "job_id": { "type": "string" } },
            "required": ["job_id"]
        }
    }));
    tools.push(json!({
        "name": "orch_job_list",
        "description": format!("{} 列出委派任务看板中的所有后台任务与协作留言板最新动态。", tag),
        "inputSchema": { "type": "object", "properties": {} }
    }));
    tools.push(json!({
        "name": "orch_job_cancel",
        "description": format!("{} 请求取消后台任务并保留工作区，外部服务可能继续执行。", tag),
        "inputSchema": {
            "type": "object",
            "properties": { "job_id": { "type": "string" } },
            "required": ["job_id"]
        }
    }));
    tools.push(json!({
        "name": "orch_flow_run",
        "description": format!("{} 启动多引擎团队协作流水线（Swarm 分组进度 + 共享留言板），并行派发多个角色任务并在 OrchRoam 看板可视化追踪。", tag),
        "inputSchema": {
            "type": "object",
            "properties": {
                "goal": { "type": "string", "description": "本次团队协作总目标" },
                "cwd": { "type": "string" },
                "isolate_workspace": { "type": "boolean" },
                "steps": {
                    "type": "array",
                    "items": {
                        "type": "object",
                        "properties": {
                            "role": { "type": "string" },
                            "target": { "type": "string" },
                            "group": { "type": "string" },
                            "prompt": { "type": "string" },
                            "readonly": { "type": "boolean" },
                            "quick": { "type": "boolean", "description": "仅在指定 Codex 只读轻量任务时可选，启用临时会话和 low 推理强度。默认关闭。" },
                            "model": { "type": "string" }
                        },
                        "required": ["role", "target", "prompt"]
                    }
                }
            },
            "required": ["goal", "steps"]
        }
    }));

    tools
}

fn text_ok(s: String) -> Value {
    json!({ "content": [{ "type": "text", "text": s }] })
}

fn text_err(s: String) -> Value {
    json!({ "isError": true, "content": [{ "type": "text", "text": s }] })
}

fn dispatch_sync(home: &Path, host: &str, target: &str, args: &Value, readonly: bool) -> Value {
    let start = std::time::Instant::now();
    let model = args["model"].as_str();
    let prompt = args["prompt"].as_str().unwrap_or("");
    let mut dispatch = crate::harnesses::Dispatch {
        quick: args["quick"].as_bool().unwrap_or(false),
        ..Default::default()
    };
    let _activity = jobs::SyncActivity::start(host, &normalize_host(target), model.unwrap_or_default());
    let result = delegate_to_sub_harness(home, host, target, prompt, model, args["cwd"].as_str(), readonly, &mut dispatch);
    jobs::trace_result(host, &normalize_host(target), model.unwrap_or_default(),
        start.elapsed().as_millis() as i64, None, &result, &dispatch);
    result.map_or_else(text_err, text_ok)
}

fn handle_tool_call(
    orch_home: &Path,
    cap_slug: &str,
    reg_opt: Option<&CapsulesRegistry>,
    current_host: &str,
    name: &str,
    args: &Value,
    last_seen_ver: &mut u64,
) -> Value {
    match name {
        "orch_bootstrap_context" => {
            let mode = args.get("mode").and_then(|v| v.as_str()).unwrap_or("workspace");
            let include_protocol = args.get("include_protocol").and_then(|v| v.as_bool()).unwrap_or(false);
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

            let mut sections: Vec<String> = Vec::new();
            sections.push(format!(
                "=== ORCHROAM RUNTIME (mode={}, capsule={}, host={}, mem=v{}) ===",
                mode, cap_slug, current_host, mem_ver
            ));
            sections.push(charter.trim().to_string());

            let active_prompts = extensions::active_cloud_prompts_text(orch_home);
            if !active_prompts.is_empty() {
                sections.push(active_prompts);
            }

            let read_profile = |dir: &Path| -> String {
                fs::read_to_string(dir.join("PROFILE.md"))
                    .or_else(|_| fs::read_to_string(dir.join("memory/profile.md")))
                    .unwrap_or_default()
            };

            // If mode == "workspace" and this capsule is NOT core & enabled_in_all, inherit Core Identity!
            if mode == "workspace" {
                if let Some(reg) = reg_opt {
                    let is_core = reg.default_slug == cap_slug;
                    let this_enabled = reg
                        .capsules
                        .iter()
                        .find(|c| c.slug == cap_slug)
                        .map(|c| c.enabled_in_all)
                        .unwrap_or(true);
                    if !is_core && this_enabled {
                        if let Some(core_cap) = reg.capsules.iter().find(|c| c.slug == reg.default_slug) {
                            let core_dir = Path::new(&core_cap.dir);
                            let cp = read_profile(core_dir);
                            let ch = fs::read_to_string(core_dir.join("memory/habits.md")).unwrap_or_default();
                            sections.push(format!(
                                "=== 继承的核心身份（{}） ===\n{}\n\n{}",
                                core_cap.repo_name,
                                cp.trim(),
                                ch.trim()
                            ));
                        }
                    }
                }
            }

            let (cur_role, _cur_tpl) = orchestration::detect_capsule_role(orch_home);
            sections.push(format!(
                "{} 按需读取已有内容，在授权范围内整理本库。不要猜测、记录密钥或自行上传。{}",
                orchestration::capsule_purpose(&cur_role),
                if mode == "all" { "项目内容写入对应项目，目标不明确时先询问。" } else { "" }
            ));
            if cur_role == "workspace" {
                let mut ws_parts = Vec::new();
                for (rel, title) in [
                    ("PROJECT.md", "项目简报与约束"),
                    ("ROADMAP.md", "当前进度与待办"),
                    ("STYLE_GUIDE.md", "文风与排版规范"),
                    ("TOPICS.md", "选题库"),
                    ("SOURCES.md", "信源清单"),
                    ("SYNTHESIS.md", "阶段结论"),
                    ("memory/pitfalls.md", "项目踩坑录"),
                    ("memory/habits.md", "项目补充约定"),
                ] {
                    if let Ok(txt) = fs::read_to_string(orch_home.join(rel)) {
                        let t = txt.trim();
                        if !t.is_empty() {
                            ws_parts.push(format!("--- {} ({}) ---\n{}", title, rel, t));
                        }
                    }
                }
                sections.push(format!("=== 当前项目工作区档案 ===\n{}", ws_parts.join("\n\n")));
            } else {
                let profile = read_profile(orch_home);
                let habits = fs::read_to_string(orch_home.join("memory/habits.md")).unwrap_or_default();
                sections.push(format!("=== 当前核心身份与习惯 ===\n{}\n\n{}", profile.trim(), habits.trim()));
            }

            // If mode == "all", attach lightweight directory index of all enabled project workspaces
            if mode == "all" {
                if let Some(reg) = reg_opt {
                    let mut idx_lines = Vec::new();
                    for c in &reg.capsules {
                        if c.slug != reg.default_slug && c.enabled_in_all {
                            let cdir = Path::new(&c.dir);
                            let (crole, ctpl) = orchestration::detect_capsule_role(cdir);
                            if crole != "workspace" {
                                continue;
                            }
                            let summary = orchestration::extract_capsule_summary(cdir, &crole);
                            let cfg = orchestration::load_orchestration(cdir);
                            idx_lines.push(format!(
                                "- `{}` ({}) | 口令: `/{}` | 模板: `{}` | 预设: `{}` | 简介: {}",
                                c.slug, c.repo_name, c.skill, ctpl, cfg.preset, summary
                            ));
                        }
                    }
                    if !idx_lines.is_empty() {
                        sections.push(format!(
                            "=== 已启用的项目工作区索引（按需用 orch_memory_search(scope=\"all\") 跨库只读检索） ===\n{}",
                            idx_lines.join("\n")
                        ));
                    }
                }
            }

            if include_protocol {
                if let Ok(proto) = fs::read_to_string(orch_home.join("core/PROTOCOL.md")) {
                    sections.push(proto.trim().to_string());
                }
            }
            text_ok(sections.join("\n\n"))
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
            let harness = args["harness"].as_str().unwrap_or("");
            dispatch_sync(orch_home, current_host, harness, args, args["readonly"].as_bool().unwrap_or(true))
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
            match api_vault::enabled_entry(orch_home, id) {
                Ok(entry) => api_vault::call_traced(&entry, prompt, sys, current_host)
                    .map_or_else(text_err, text_ok),
                Err(e) => {
                    jobs::trace_result(current_host, &format!("api:{id}"), "", 0, None,
                        &Err(e.clone()), &Default::default());
                    text_err(e)
                }
            }
        }
        "orch_memory_search" => {
            let kw = args.get("keyword").and_then(|v| v.as_str()).unwrap_or("").to_lowercase();
            let scope = args.get("scope").and_then(|v| v.as_str()).unwrap_or("current");
            let mut dirs_to_search: Vec<(String, PathBuf)> = Vec::new();
            if scope == "all" {
                if let Some(reg) = reg_opt {
                    for c in &reg.capsules {
                        if c.slug == reg.default_slug || c.enabled_in_all {
                            dirs_to_search.push((c.repo_name.clone(), PathBuf::from(&c.dir)));
                        }
                    }
                }
            }
            if dirs_to_search.is_empty() {
                dirs_to_search.push((cap_slug.to_string(), orch_home.to_path_buf()));
            }

            let mut hits = Vec::new();
            for (label, dir) in dirs_to_search {
                for rel in ["memory/profile.md", "memory/habits.md", "memory/decisions.jsonl"] {
                    if let Ok(txt) = fs::read_to_string(dir.join(rel)) {
                        for (idx, line) in txt.lines().enumerate() {
                            if line.to_lowercase().contains(&kw) {
                                hits.push(format!("[{}] {}:{}: {}", label, rel, idx + 1, line));
                            }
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
            let scope = args.get("scope").and_then(|v| v.as_str()).unwrap_or("current");
            let target_dir = if scope == "core" && reg_opt.is_some() {
                let Some(core) = reg_opt.and_then(|r| r.capsules.iter().find(|c| c.slug == r.default_slug)) else {
                    return text_err("核心身份不可用，请重新挂载".into());
                };
                let path = PathBuf::from(&core.dir);
                if !path.is_dir() { return text_err("核心身份目录不存在".into()); }
                path
            } else {
                orch_home.to_path_buf()
            };
            match memory_store::add_habit(&target_dir, cat, text, reason, current_host) {
                Ok((ev, added)) => {
                    *last_seen_ver = ev.ver;
                    if added {
                        text_ok(format!("已记录习惯 [scope={}, id={}, v={}]: [{}] {}", scope, ev.id, ev.ver, ev.category, ev.text))
                    } else {
                        text_ok(format!("习惯已存在（跳过重复）: {}", ev.text))
                    }
                }
                Err(e) => text_err(e),
            }
        }
        "orch_capture_chat" => {
            crate::chat_capture::receive(orch_home, cap_slug, args).map_or_else(text_err,text_ok)
        }
        "orch_archive_conversation" => {
            if args["capsule"].as_str().is_none_or(|s| s.trim().is_empty()) {
                return text_err("请明确指定要归档的项目仓库。".into());
            }
            match crate::sessions::import_dialogue(orch_home, args["content"].as_str().unwrap_or("")) {
                Ok(path) => text_ok(format!("已保存到本机工作副本 {cap_slug}/{path}，尚未上传。请在工作台确认双向同步。")),
                Err(e) => text_err(e),
            }
        }
        "orch_memory_tree" => {
            let mut trees = Vec::new();
            if let Some(reg) = reg_opt {
                for c in &reg.capsules {
                    if c.slug == reg.default_slug || c.enabled_in_all {
                        trees.push(memory_store::build_memory_tree(Path::new(&c.dir), &c.slug, &c.repo_name));
                    }
                }
            } else {
                trees.push(memory_store::build_memory_tree(orch_home, cap_slug, cap_slug));
            }
            jobs::record_trace("memory_tree", "L0", 1, 0, true, &format!("浏览 {} 个仓库目录树", trees.len()));
            text_ok(trees.join("\n\n"))
        }
        "orch_memory_read" => {
            let rel = args.get("path").and_then(|v| v.as_str()).unwrap_or("");
            let level = args.get("level").and_then(|v| v.as_str()).unwrap_or("L2");
            match memory_store::read_memory_layered(orch_home, rel, level) {
                Ok(content) => {
                    let est_tok = (content.len() / 4) as u64;
                    jobs::record_trace("memory_read", level, 1, est_tok, true, &format!("{}/{}", cap_slug, rel));
                    text_ok(content)
                }
                Err(e) => text_err(e),
            }
        }
        "orch_memory_recall" => {
            let intent = args.get("intent").and_then(|v| v.as_str()).unwrap_or("");
            let top_k = args.get("top_k").and_then(|v| v.as_u64()).unwrap_or(5) as usize;
            let mut targets = Vec::new();
            if let Some(reg) = reg_opt {
                for c in &reg.capsules {
                    if c.slug == reg.default_slug || c.enabled_in_all {
                        targets.push((c.slug.clone(), PathBuf::from(&c.dir)));
                    }
                }
            } else {
                targets.push((cap_slug.to_string(), orch_home.to_path_buf()));
            }
            let hits = memory_store::recall_memories(&targets, intent, top_k);
            jobs::record_trace("memory_recall", "hybrid", 1, 0, true, &format!("intent='{}' -> {} hits", intent.chars().take(40).collect::<String>(), hits.len()));
            if hits.is_empty() {
                text_ok(format!("未命中与「{}」直接相关的历史过程记忆或否决方案。", intent))
            } else {
                let lines: Vec<String> = hits
                    .into_iter()
                    .map(|h| format!("[{}/{} · score={:.1}] {}\n{}", h.capsule, h.kind, h.score, h.title, h.body))
                    .collect();
                text_ok(lines.join("\n\n"))
            }
        }
        "orch_memory_add_procedure" => {
            let title = args.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let trigger = args.get("trigger").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let steps: Vec<String> = args
                .get("steps")
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default();
            let verify = args.get("verify").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let tags: Vec<String> = args
                .get("tags")
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default();
            match memory_store::upsert_procedure(
                orch_home,
                memory_store::ProcedureItem {
                    id: String::new(),
                    title,
                    trigger,
                    steps,
                    verify,
                    tags,
                    status: "active".to_string(),
                    hits: 0,
                    last_hit_at: String::new(),
                    created_at: String::new(),
                    source: current_host.to_string(),
                },
            ) {
                Ok(p) => text_ok(format!("已沉淀过程记忆 [{}]: {}", p.id, p.title)),
                Err(e) => text_err(e),
            }
        }
        "orch_propose_evolution" => {
            let scope = args.get("scope").and_then(|v| v.as_str()).unwrap_or("workspace").to_string();
            let kind = args.get("kind").and_then(|v| v.as_str()).unwrap_or("procedure").to_string();
            let title = args.get("title").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let content = args.get("content").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let trigger = args.get("trigger").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let verify = args.get("verify").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let evidence = args.get("evidence").and_then(|v| v.as_str()).unwrap_or("对话反思").to_string();
            let steps: Vec<String> = args
                .get("steps")
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default();
            let rejected: Vec<String> = args
                .get("rejected")
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default();
            match memory_store::add_evolution_proposal(
                orch_home,
                memory_store::EvolutionProposal {
                    id: String::new(),
                    created_at: String::new(),
                    scope,
                    kind,
                    title,
                    content,
                    trigger,
                    steps,
                    verify,
                    rejected,
                    evidence,
                    status: "pending".to_string(),
                },
            ) {
                Ok(p) => text_ok(format!("已提交进化建议 [{}] 至待审队列（请在 OrchRoam 记忆中心确认采纳）：{}", p.id, p.title)),
                Err(e) => text_err(e),
            }
        }
        "orch_job_spawn" => {
            let target = args.get("target").or_else(||args.get("harness"))
                .and_then(Value::as_str).unwrap_or("").to_string();
            let prompt = args.get("prompt").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let model = args.get("model").and_then(|v| v.as_str()).map(String::from);
            let cwd = args.get("cwd").and_then(|v| v.as_str()).map(String::from);
            let readonly = args.get("readonly").and_then(|v| v.as_bool()).unwrap_or(true);
            let isolate = args.get("isolate_workspace").and_then(|v| v.as_bool()).unwrap_or(false);
            let role = args.get("role").and_then(|v| v.as_str()).map(String::from);
            let group_name = args.get("group_name").and_then(|v| v.as_str()).map(String::from);
            match jobs::spawn_async_job(
                orch_home.to_path_buf(),
                current_host.to_string(),
                target,
                prompt,
                model,
                cwd,
                readonly,
                isolate,
                args["quick"].as_bool().unwrap_or(false),
                None,
                group_name,
                role,
            ) {
                Ok(j) => text_ok(serde_json::to_string_pretty(&j).unwrap_or_default()),
                Err(e) => text_err(e),
            }
        }
        "orch_job_status" => {
            let jid = args.get("job_id").and_then(|v| v.as_str()).unwrap_or("");
            match jobs::load_job(jid) {
                Some(j) => text_ok(serde_json::to_string_pretty(&j).unwrap_or_default()),
                None => text_err(format!("未找到任务 {}", jid)),
            }
        }
        "orch_job_list" => {
            let snap = jobs::snapshot_board();
            text_ok(serde_json::to_string_pretty(&snap).unwrap_or_default())
        }
        "orch_job_cancel" => {
            let jid = args.get("job_id").and_then(|v| v.as_str()).unwrap_or("");
            match jobs::cancel_job(jid) {
                Ok(m) => text_ok(m),
                Err(e) => text_err(e),
            }
        }
        "orch_flow_run" => {
            let goal = args.get("goal").and_then(|v| v.as_str()).unwrap_or("协作流水线").to_string();
            let cwd = args.get("cwd").and_then(|v| v.as_str()).map(String::from);
            let isolate = args.get("isolate_workspace").and_then(|v| v.as_bool()).unwrap_or(false);
            let steps = args.get("steps").and_then(|v| v.as_array()).cloned().unwrap_or_default();
            if steps.is_empty() {
                return text_err("steps 不能为空".to_string());
            }
            if steps.iter().any(|s| ["prompt", "target"].iter().any(|k| s[*k].as_str().unwrap_or("").trim().is_empty())) {
                return text_err("每个步骤都需要 target 和 prompt，未提交任何任务。".into());
            }
            let writes = steps.iter().filter(|s| s["readonly"].as_bool() == Some(false)).count();
            let isolate = isolate || writes > 1;
            let flow_id = jobs::gen_id("flow");
            let mut errors = vec![];
            let mut group_map: Vec<(String, Vec<String>)> = Vec::new();
            jobs::post_board_message(&flow_id, &format!("@{}", current_host), "@all", "brief", &format!("启动团队协作 {}", flow_id));

            for st in steps {
                let role = st.get("role").and_then(|v| v.as_str()).unwrap_or("worker").to_string();
                let target = st.get("target").and_then(|v| v.as_str()).unwrap_or("codex").to_string();
                let grp = st.get("group").and_then(|v| v.as_str()).unwrap_or("并行阶段").to_string();
                let pr = st.get("prompt").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let ro = st.get("readonly").and_then(|v| v.as_bool()).unwrap_or(true);
                let model = st.get("model").and_then(|v| v.as_str()).map(String::from);
                match jobs::spawn_async_job(
                    orch_home.to_path_buf(),
                    current_host.to_string(),
                    target,
                    pr,
                    model,
                    cwd.clone(),
                    ro,
                    isolate,
                    st["quick"].as_bool().unwrap_or(false),
                    Some(flow_id.clone()),
                    Some(grp.clone()),
                    Some(format!("@{}", role)),
                ) {
                    Err(e) => errors.push(format!("{role}: {e}")),
                    Ok(job) => {
                        if let Some(existing) = group_map.iter_mut().find(|(g, _)| *g == grp) {
                            existing.1.push(job.id);
                        } else {
                            group_map.push((grp, vec![job.id]));
                        }
                    }
                }
            }
            let flow = jobs::FlowRecord {
                id: flow_id,
                goal,
                template_id: String::new(),
                created_at_ms: chrono::Utc::now().timestamp_millis(),
                groups: group_map
                    .into_iter()
                    .map(|(name, job_ids)| jobs::FlowGroup { name, job_ids })
                    .collect(),
            };
            if !flow.groups.is_empty() {
                if let Err(e) = jobs::save_flow(&flow) { errors.push(format!("工作流保存失败: {e}")); }
            }
            let info = serde_json::to_string_pretty(&flow).unwrap_or_default();
            if errors.is_empty() { text_ok(info) } else {
                text_err(format!("派发未全部成功，请勿重复提交已有任务。{}\n{}", errors.join("；"), info))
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
            let rejected: Vec<String> = args
                .get("rejected")
                .and_then(|v| v.as_array())
                .map(|arr| arr.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                .unwrap_or_default();
            let reason = if domain.is_empty() || domain == "general" {
                trigger.to_string()
            } else {
                format!("[{}] {}", domain, trigger)
            };
            match memory_store::log_decision_rich(orch_home, rule, &reason, rejected, current_host) {
                Ok(d) => text_ok(format!("已记录决策 [{}]: {}（已否决项 {} 条）", d.id, d.decision, d.rejected.len())),
                Err(e) => text_err(e),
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
        "orch_agy_run" => dispatch_sync(orch_home, current_host, "antigravity", args, true),
        "orch_codex_run" => dispatch_sync(orch_home, current_host, "codex", args,
            args["sandbox"].as_str() != Some("workspace-write")),
        _ => text_err(format!("Unknown tool: {}", name)),
    }
}
