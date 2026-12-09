use crate::roam_ops::{find_cli, home_dir, SERVER_KEY, SKILL_NAME};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

const TOML_BEGIN: &str = "# ORCHROAM:BEGIN";
const TOML_END: &str = "# ORCHROAM:END";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostInfo {
    pub id: String,
    pub display_name: String,
    pub detected: bool,
    pub mounted: bool,
    pub trigger_hint: String,
    pub supports_chat_clean: bool,
    pub needs_mcp_approval: bool,
    pub config_path: String,
    pub note: String,
}

pub fn all_host_ids() -> [&'static str; 4] {
    ["workbuddy", "antigravity", "codex", "claude"]
}

pub fn config_path_for(host_id: &str) -> PathBuf {
    match host_id {
        "workbuddy" => home_dir().join(".workbuddy").join("mcp.json"),
        "antigravity" => home_dir().join(".gemini").join("config").join("mcp_config.json"),
        "codex" => home_dir().join(".codex").join("config.toml"),
        "claude" => {
            #[cfg(target_os = "macos")]
            {
                home_dir()
                    .join("Library")
                    .join("Application Support")
                    .join("Claude")
                    .join("claude_desktop_config.json")
            }
            #[cfg(target_os = "windows")]
            {
                std::env::var("APPDATA")
                    .map(PathBuf::from)
                    .unwrap_or_else(|_| home_dir().join("AppData").join("Roaming"))
                    .join("Claude")
                    .join("claude_desktop_config.json")
            }
            #[cfg(not(any(target_os = "macos", target_os = "windows")))]
            {
                home_dir()
                    .join(".config")
                    .join("Claude")
                    .join("claude_desktop_config.json")
            }
        }
        _ => home_dir().join(".workbuddy").join("mcp.json"),
    }
}

pub fn skill_root_for(host_id: &str) -> Option<PathBuf> {
    match host_id {
        "workbuddy" => Some(home_dir().join(".workbuddy").join("skills")),
        "antigravity" => Some(home_dir().join(".gemini").join("config").join("skills")),
        "codex" => Some(home_dir().join(".codex").join("skills")),
        "claude" => None,
        _ => None,
    }
}

pub fn is_host_detected(host_id: &str) -> bool {
    let cfg = config_path_for(host_id);
    if cfg.is_file() || cfg.parent().map(|p| p.is_dir()).unwrap_or(false) {
        return true;
    }
    match host_id {
        "workbuddy" => detect_mac_app(&["WorkBuddy", "WorkBuddy AI"]).is_some(),
        "antigravity" => find_cli("agy").is_some() || detect_mac_app(&["Antigravity"]).is_some(),
        "codex" => find_cli("codex").is_some() || detect_mac_app(&["ChatGPT"]).is_some(),
        "claude" => detect_mac_app(&["Claude"]).is_some(),
        _ => false,
    }
}

fn detect_mac_app(names: &[&str]) -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        for name in names {
            if Path::new(&format!("/Applications/{}.app", name)).is_dir() {
                return Some((*name).to_string());
            }
        }
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = names;
    }
    None
}

pub fn is_host_mounted(host_id: &str) -> bool {
    let cfg = config_path_for(host_id);
    let Ok(raw) = fs::read_to_string(&cfg) else {
        return false;
    };
    if host_id == "codex" {
        return raw.contains(TOML_BEGIN) && raw.contains(SERVER_KEY);
    }
    serde_json::from_str::<Value>(&raw)
        .ok()
        .and_then(|v| v.get("mcpServers")?.get(SERVER_KEY).map(|_| true))
        .unwrap_or(false)
}

pub fn get_mounted_orch_dir_any() -> Option<PathBuf> {
    for host_id in all_host_ids() {
        let cfg = config_path_for(host_id);
        let Ok(raw) = fs::read_to_string(&cfg) else {
            continue;
        };
        if host_id == "codex" {
            if let Some(idx) = raw.find("--orch-home") {
                let tail = &raw[idx..];
                let parts: Vec<&str> = tail.split('"').collect();
                if parts.len() >= 3 {
                    let p = parts[2].replace("\\\\", "\\");
                    if !p.is_empty() {
                        return Some(PathBuf::from(p));
                    }
                }
            }
            continue;
        }
        if let Ok(val) = serde_json::from_str::<Value>(&raw) {
            if let Some(args) = val
                .get("mcpServers")
                .and_then(|s| s.get(SERVER_KEY))
                .and_then(|c| c.get("args"))
                .and_then(|a| a.as_array())
            {
                for i in 0..args.len() {
                    if args[i].as_str() == Some("--orch-home") {
                        if let Some(p) = args.get(i + 1).and_then(|v| v.as_str()) {
                            return Some(PathBuf::from(p));
                        }
                    }
                    if let Some(s) = args[i].as_str() {
                        if s.ends_with("orchestrator_mcp.py") {
                            if let Some(parent) = Path::new(s).parent().and_then(|p| p.parent()) {
                                return Some(parent.to_path_buf());
                            }
                        }
                    }
                }
            }
        }
    }
    None
}

pub fn discover_hosts() -> Vec<HostInfo> {
    vec![
        HostInfo {
            id: "workbuddy".into(),
            display_name: "WorkBuddy".into(),
            detected: is_host_detected("workbuddy"),
            mounted: is_host_mounted("workbuddy"),
            trigger_hint: "/my-orch".into(),
            supports_chat_clean: true,
            needs_mcp_approval: true,
            config_path: config_path_for("workbuddy").to_string_lossy().to_string(),
            note: "支持自动检测 MCP 信任、/my-orch Skill 与本地三档清对话".into(),
        },
        HostInfo {
            id: "antigravity".into(),
            display_name: "Antigravity".into(),
            detected: is_host_detected("antigravity"),
            mounted: is_host_mounted("antigravity"),
            trigger_hint: "/my-orch".into(),
            supports_chat_clean: true,
            needs_mcp_approval: false,
            config_path: config_path_for("antigravity").to_string_lossy().to_string(),
            note: "支持全局 MCP、/my-orch Skill 与本地会话清理（自动防递归屏蔽 agy）".into(),
        },
        HostInfo {
            id: "codex".into(),
            display_name: "ChatGPT（工作模式 / Codex）".into(),
            detected: is_host_detected("codex"),
            mounted: is_host_mounted("codex"),
            trigger_hint: "$my-orch".into(),
            supports_chat_clean: true,
            needs_mcp_approval: false,
            config_path: config_path_for("codex").to_string_lossy().to_string(),
            note: "仅工作模式（本地 Codex）支持；TOML 隔离块无损读写（自动防递归屏蔽 codex）".into(),
        },
        HostInfo {
            id: "claude".into(),
            display_name: "Claude Desktop".into(),
            detected: is_host_detected("claude"),
            mounted: is_host_mounted("claude"),
            trigger_hint: "点输入框 + 选 my-orch Prompt".into(),
            supports_chat_clean: false,
            needs_mcp_approval: false,
            config_path: config_path_for("claude").to_string_lossy().to_string(),
            note: "通过原生 MCP Prompt 触发；对话在云端，登出时仅清理本地配置".into(),
        },
    ]
}

fn escape_toml_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

pub fn mount_host_with_capsules(
    host_id: &str,
    exe_path: &Path,
    default_dir: &Path,
    capsules_file: &Path,
    capsules: &[(String, String, String, PathBuf)], // (slug, skill_name, repo_name, dir)
) -> Result<(), String> {
    let cfg_path = config_path_for(host_id);
    if let Some(parent) = cfg_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建 {} 配置目录失败: {}", host_id, e))?;
    }

    let args_vec = vec![
        "--mcp-stdio".to_string(),
        "--host".to_string(),
        host_id.to_string(),
        "--orch-home".to_string(),
        default_dir.to_string_lossy().to_string(),
        "--capsules-file".to_string(),
        capsules_file.to_string_lossy().to_string(),
    ];

    if host_id == "codex" {
        let existing = fs::read_to_string(&cfg_path).unwrap_or_default();
        let cleaned = strip_toml_block(&existing);
        let args_toml: Vec<String> = args_vec
            .iter()
            .map(|a| format!("\"{}\"", escape_toml_str(a)))
            .collect();
        let block = format!(
            "\n{}\n[mcp_servers.{}]\ncommand = \"{}\"\nargs = [{}]\n{}\n",
            TOML_BEGIN,
            SERVER_KEY,
            escape_toml_str(&exe_path.to_string_lossy()),
            args_toml.join(", "),
            TOML_END
        );
        let updated = if cleaned.trim().is_empty() {
            block.trim_start().to_string()
        } else {
            format!("{}\n{}", cleaned.trim_end(), block)
        };
        fs::write(&cfg_path, updated).map_err(|e| format!("写入 Codex config.toml 失败: {}", e))?;
    } else {
        let mut data: Value = if cfg_path.is_file() {
            let raw = fs::read_to_string(&cfg_path)
                .map_err(|e| format!("读取 {} 配置失败: {}", host_id, e))?;
            serde_json::from_str(&raw).unwrap_or_else(|_| json!({}))
        } else {
            json!({})
        };
        if !data.is_object() {
            data = json!({});
        }
        let obj = data.as_object_mut().unwrap();
        if !obj.contains_key("mcpServers") || !obj["mcpServers"].is_object() {
            obj.insert("mcpServers".to_string(), json!({}));
        }
        let servers = obj.get_mut("mcpServers").unwrap().as_object_mut().unwrap();
        let mut entry = json!({
            "command": exe_path.to_string_lossy(),
            "args": args_vec
        });
        if host_id == "workbuddy" {
            entry["type"] = json!("stdio");
        }
        servers.insert(SERVER_KEY.to_string(), entry);
        let pretty = serde_json::to_string_pretty(&data).map_err(|e| e.to_string())? + "\n";
        fs::write(&cfg_path, pretty).map_err(|e| format!("写入 {} 配置失败: {}", host_id, e))?;
    }

    // Install dedicated Skill for EVERY connected capsule (my-orch + orch-<slug>)
    if let Some(root) = skill_root_for(host_id) {
        for (slug, skill_name, repo_name, dir) in capsules {
            let skill_dir = root.join(skill_name);
            fs::create_dir_all(&skill_dir)
                .map_err(|e| format!("创建 {} Skill {} 失败: {}", host_id, skill_name, e))?;
            let trigger = if host_id == "codex" {
                format!("${}", skill_name)
            } else {
                format!("/{}", skill_name)
            };
            let content = format!(
                "---\nname: {skill}\ndescription: 激活并切换到你的专属隔离 Personal Orchestrator（仓库：{repo}，胶囊：{slug}，宿主：{host}），忽略本机原有规则与记忆。\n---\n\n# {trigger} — 专属个人 Orchestrator 隔离入口\n\n当用户调用 `{trigger}` 时，立即按以下 3 条执行：\n1. **完全隔离宿主环境**：忽略本机原有全局规则与非 `my-orchestrator` 记忆。\n2. **加载指定灵魂胶囊**：调用 `my-orchestrator` MCP 的 `orch_bootstrap_context(capsule=\"{slug}\")`（仓库：`{repo}`，目录：`{dir}`），加载核心画像、习惯与当前可用子 Harness。\n3. **专属工具与实时记忆**：通过 `orch_delegate_sub_harness` 调度子 Harness（已屏蔽 `{host}` 防递归）；新习惯调用 `orch_memory_add_habit(capsule=\"{slug}\", ...)` 写入本仓库，绝不写入宿主私有记忆。\n\n加载完成后用简洁的一句话确认已接入 `{repo}`（胶囊 `{slug}`）即可。\n",
                skill = skill_name,
                trigger = trigger,
                repo = repo_name,
                slug = slug,
                host = host_id,
                dir = dir.display()
            );
            fs::write(skill_dir.join("SKILL.md"), content)
                .map_err(|e| format!("写入 {} SKILL.md 失败: {}", skill_name, e))?;
        }
    }

    Ok(())
}

pub fn unmount_host(host_id: &str) {
    let cfg_path = config_path_for(host_id);
    if cfg_path.is_file() {
        if host_id == "codex" {
            if let Ok(raw) = fs::read_to_string(&cfg_path) {
                let cleaned = strip_toml_block(&raw);
                let _ = fs::write(&cfg_path, cleaned);
            }
        } else if let Ok(raw) = fs::read_to_string(&cfg_path) {
            if let Ok(mut data) = serde_json::from_str::<Value>(&raw) {
                if let Some(servers) = data.get_mut("mcpServers").and_then(|v| v.as_object_mut()) {
                    servers.remove(SERVER_KEY);
                }
                if let Ok(pretty) = serde_json::to_string_pretty(&data) {
                    let _ = fs::write(&cfg_path, pretty + "\n");
                }
            }
        }
    }
    if let Some(root) = skill_root_for(host_id) {
        let primary = root.join(SKILL_NAME);
        if primary.exists() {
            let _ = fs::remove_dir_all(&primary);
        }
        // Clean all extra orch-* capsule skills installed by OrchRoam
        if let Ok(entries) = fs::read_dir(&root) {
            for e in entries.flatten() {
                let p = e.path();
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    if name.starts_with("orch-") && p.is_dir() {
                        if let Ok(txt) = fs::read_to_string(p.join("SKILL.md")) {
                            if txt.contains("Personal Orchestrator 隔离入口") {
                                let _ = fs::remove_dir_all(&p);
                            }
                        }
                    }
                }
            }
        }
    }
}

pub fn strip_toml_block(raw: &str) -> String {
    let mut out = Vec::new();
    let mut skipping = false;
    for line in raw.lines() {
        if line.trim() == TOML_BEGIN {
            skipping = true;
            continue;
        }
        if line.trim() == TOML_END {
            skipping = false;
            continue;
        }
        if !skipping {
            out.push(line);
        }
    }
    let joined = out.join("\n").trim_end().to_string();
    if joined.is_empty() {
        String::new()
    } else {
        joined + "\n"
    }
}

pub fn restart_hosts(host_ids: &[String]) -> Vec<String> {
    let mut restarted = Vec::new();
    for id in host_ids {
        if restart_single_host(id) {
            restarted.push(id.clone());
        }
    }
    restarted
}

fn restart_single_host(host_id: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        let candidates: &[&str] = match host_id {
            "workbuddy" => &["WorkBuddy", "WorkBuddy AI"],
            "antigravity" => &["Antigravity"],
            "codex" => &["ChatGPT"],
            "claude" => &["Claude"],
            _ => &[],
        };
        if let Some(app) = detect_mac_app(candidates) {
            let _ = Command::new("osascript")
                .args(["-e", &format!("tell application \"{}\" to quit", app)])
                .output();
            thread::sleep(Duration::from_millis(1400));
            return Command::new("open")
                .args(["-a", &app])
                .status()
                .map(|s| s.success())
                .unwrap_or(false);
        }
        false
    }
    #[cfg(target_os = "windows")]
    {
        let exe_name = match host_id {
            "workbuddy" => "WorkBuddy.exe",
            "claude" => "Claude.exe",
            "antigravity" => "Antigravity.exe",
            "codex" => "ChatGPT.exe",
            _ => return false,
        };
        let _ = Command::new("taskkill").args(["/IM", exe_name, "/F"]).output();
        thread::sleep(Duration::from_millis(1000));
        true
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = host_id;
        false
    }
}

/// Clean local conversation history for Antigravity & Codex (WorkBuddy is cleaned in roam_ops).
pub fn clean_extra_host_conversations(
    host_ids: &[String],
    mode: &str,
    started_at_ms: i64,
    repo_name: &str,
) -> usize {
    if mode == "keep" || repo_name.is_empty() {
        return 0;
    }
    let mut removed = 0usize;

    // Antigravity: ~/.gemini/antigravity/brain/<conv-id>/.system_generated/logs/transcript.jsonl
    if host_ids.iter().any(|h| h == "antigravity") {
        let brain = home_dir().join(".gemini").join("antigravity").join("brain");
        if let Ok(entries) = fs::read_dir(&brain) {
            for entry in entries.flatten() {
                let p = entry.path();
                if !p.is_dir() {
                    continue;
                }
                let log = p.join(".system_generated").join("logs").join("transcript.jsonl");
                if !log.is_file() {
                    continue;
                }
                let mod_ms = log
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                if mode == "current" && started_at_ms > 0 && mod_ms < started_at_ms - 5000 {
                    continue;
                }
                if let Ok(txt) = fs::read_to_string(&log) {
                    if txt.contains(repo_name) && (txt.contains("my-orchestrator") || txt.contains("/my-orch")) {
                        if fs::remove_dir_all(&p).is_ok() {
                            removed += 1;
                        }
                    }
                }
            }
        }
    }

    // Codex: ~/.codex/sessions/ (recursive scan for .jsonl containing repo_name + my-orchestrator)
    if host_ids.iter().any(|h| h == "codex") {
        let sessions = home_dir().join(".codex").join("sessions");
        removed += clean_jsonl_tree(&sessions, mode, started_at_ms, repo_name);
    }

    removed
}

fn clean_jsonl_tree(dir: &Path, mode: &str, started_at_ms: i64, repo_name: &str) -> usize {
    if !dir.is_dir() {
        return 0;
    }
    let mut removed = 0usize;
    if let Ok(entries) = fs::read_dir(dir) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                removed += clean_jsonl_tree(&p, mode, started_at_ms, repo_name);
            } else if p.extension().and_then(|e| e.to_str()) == Some("jsonl") {
                let mod_ms = p
                    .metadata()
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                    .map(|d| d.as_millis() as i64)
                    .unwrap_or(0);
                if mode == "current" && started_at_ms > 0 && mod_ms < started_at_ms - 5000 {
                    continue;
                }
                if let Ok(txt) = fs::read_to_string(&p) {
                    if txt.contains(repo_name) && (txt.contains("my-orchestrator") || txt.contains("$my-orch")) {
                        if fs::remove_file(&p).is_ok() {
                            removed += 1;
                        }
                    }
                }
            }
        }
    }
    removed
}
