use crate::harnesses;
use crate::roam_ops::{find_cli, home_dir, SERVER_KEY, SKILL_ALL_NAME, SKILL_NAME};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

const TOML_BEGIN: &str = "# ORCHROAM:BEGIN";
const TOML_END: &str = "# ORCHROAM:END";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HostInfo {
    pub id: String,
    pub display_name: String,
    pub detected: bool,
    pub mounted: bool,
    pub running: bool,
    pub mcp_configured: bool,
    pub mcp_approved: bool,
    pub needs_restart: bool,
    pub missing_skills: Vec<String>,
    pub ready: bool,
    /// "not_mounted" | "needs_restart" | "needs_mcp_approval" | "needs_skills" | "ready"
    pub status_code: String,
    pub status_label: String,
    pub guidance_steps: Vec<String>,
    pub trigger_prefix: String,
    pub trigger_hint: String,
    pub supports_chat_clean: bool,
    pub needs_mcp_approval: bool,
    pub config_path: String,
    pub note: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct HostStateFile {
    #[serde(default)]
    restarted_at_ms: HashMap<String, i64>,
}

fn host_state_path() -> PathBuf {
    home_dir().join(".orchroam-host-state.json")
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn load_host_state() -> HostStateFile {
    fs::read_to_string(host_state_path())
        .ok()
        .and_then(|raw| serde_json::from_str(&raw).ok())
        .unwrap_or_default()
}

pub fn mark_host_restarted(host_id: &str) {
    let mut st = load_host_state();
    st.restarted_at_ms.insert(host_id.to_string(), now_ms());
    if let Ok(body) = serde_json::to_string_pretty(&st) {
        let _ = fs::write(host_state_path(), body + "\n");
    }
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

/// Fast, non-blocking process check for desktop host app (NEVER invokes CLI or MCP).
pub fn is_host_running(host_id: &str) -> bool {
    #[cfg(target_os = "macos")]
    {
        let patterns: &[&str] = match host_id {
            "workbuddy" => &["WorkBuddy"],
            "antigravity" => &["Antigravity"],
            "codex" => &["ChatGPT"],
            "claude" => &["Claude"],
            _ => &[],
        };
        for pat in patterns {
            if let Ok(out) = Command::new("/usr/bin/pgrep").args(["-f", pat]).output() {
                if out.status.success() {
                    let s = String::from_utf8_lossy(&out.stdout);
                    if !s.trim().is_empty() {
                        return true;
                    }
                }
            }
        }
        false
    }
    #[cfg(target_os = "windows")]
    {
        let exe = match host_id {
            "workbuddy" => "WorkBuddy.exe",
            "antigravity" => "Antigravity.exe",
            "codex" => "ChatGPT.exe",
            "claude" => "Claude.exe",
            _ => return false,
        };
        if let Ok(out) = Command::new("tasklist")
            .args(["/FI", &format!("IMAGENAME eq {}", exe)])
            .output()
        {
            let txt = String::from_utf8_lossy(&out.stdout).to_lowercase();
            return txt.contains(&exe.to_lowercase());
        }
        false
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        let _ = host_id;
        false
    }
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

pub fn is_workbuddy_mcp_approved() -> bool {
    let p = home_dir().join(".workbuddy").join("mcp-approvals.json");
    let Ok(raw) = fs::read_to_string(&p) else {
        return false;
    };
    parse_workbuddy_mcp_approved(&raw)
}

pub(crate) fn parse_workbuddy_mcp_approved(raw: &str) -> bool {
    let Ok(val) = serde_json::from_str::<Value>(raw) else {
        return false;
    };
    if let Some(obj) = val.as_object() {
        for (k, v) in obj {
            if k == SERVER_KEY || k.ends_with(&format!("::{}", SERVER_KEY)) || k.contains(SERVER_KEY) {
                if v.as_i64().map(|ts| ts > 0).unwrap_or(false)
                    || v.as_u64().map(|ts| ts > 0).unwrap_or(false)
                    || v.as_bool() == Some(true)
                    || v.as_str()
                        .map(|s| matches!(s, "approved" | "trusted" | "allow"))
                        .unwrap_or(false)
                    || v.get("approved").and_then(|b| b.as_bool()) == Some(true)
                {
                    return true;
                }
            }
        }
    }
    false
}

fn config_mtime_ms(host_id: &str) -> i64 {
    config_path_for(host_id)
        .metadata()
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn compute_missing_skills(host_id: &str, expected_skills: &[String]) -> Vec<String> {
    // Claude Desktop uses dynamic MCP Prompts (no local skill files)
    let Some(root) = skill_root_for(host_id) else {
        return Vec::new();
    };
    let mut missing = Vec::new();
    for s in expected_skills {
        if !root.join(s).join("SKILL.md").is_file() {
            missing.push(s.clone());
        }
    }
    missing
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
    discover_hosts_with_skills(&[])
}

pub fn discover_hosts_with_skills(expected_skills: &[String]) -> Vec<HostInfo> {
    let st = load_host_state();
    let specs: [(&str, &str, &str, &str, bool, bool, &str); 4] = [
        (
            "workbuddy",
            "WorkBuddy",
            "/",
            "/orch-all",
            true,
            true,
            "支持自动检测 MCP 信任、专属 Skill 与本地三档清对话",
        ),
        (
            "antigravity",
            "Antigravity",
            "/",
            "/orch-all",
            true,
            false,
            "支持全局 MCP、专属 Skill 与本地会话清理（自动防递归屏蔽 agy）",
        ),
        (
            "codex",
            "ChatGPT（工作模式 / Codex）",
            "$",
            "$orch-all",
            true,
            false,
            "仅工作模式（本地 Codex）支持；TOML 隔离块无损读写（自动防递归屏蔽 codex）",
        ),
        (
            "claude",
            "Claude Desktop",
            "prompt:",
            "点输入框 + 选 orch-all Prompt",
            false,
            false,
            "通过原生 MCP Prompt 触发；对话在云端，登出时仅清理本地配置",
        ),
    ];

    specs
        .iter()
        .map(|(id, name, prefix, hint, clean, needs_appr, note)| {
            let detected = is_host_detected(id);
            let mcp_configured = is_host_mounted(id);
            let running = is_host_running(id);
            let mcp_approved = if *id == "workbuddy" {
                is_workbuddy_mcp_approved()
            } else {
                mcp_configured
            };

            let cfg_mtime = config_mtime_ms(id);
            let last_restart = st.restarted_at_ms.get(*id).copied().unwrap_or(0);
            // If host is currently running and config was modified AFTER our last restart record,
            // it likely needs a single-host restart (except WorkBuddy when already approved).
            let needs_restart = mcp_configured
                && running
                && cfg_mtime > last_restart + 2000
                && !(*id == "workbuddy" && mcp_approved);

            let missing_skills = if mcp_configured && !expected_skills.is_empty() {
                compute_missing_skills(id, expected_skills)
            } else {
                Vec::new()
            };

            let (status_code, status_label, guidance_steps) = if !mcp_configured {
                (
                    "not_mounted".to_string(),
                    if detected { "未启用".to_string() } else { "未检测到".to_string() },
                    vec!["点击「启用此主控」即可写入 my-orchestrator MCP 配置与当前仓库 Skill。".to_string()],
                )
            } else if *id == "workbuddy" && !mcp_approved {
                let mut steps = Vec::new();
                if needs_restart {
                    steps.push("若 WorkBuddy 已打开，请点击下方「单独重启 WorkBuddy」加载最新 MCP 配置。".to_string());
                }
                steps.push("在 WorkBuddy 进入「设置 → 安全中心 → 工具管控」，找到 my-orchestrator 点击信任/开启。".to_string());
                steps.push("信任后本面板会自动检测并转为「已就绪」。".to_string());
                (
                    "needs_mcp_approval".to_string(),
                    "需信任 MCP 服务".to_string(),
                    steps,
                )
            } else if needs_restart {
                let step = match *id {
                    "antigravity" => vec![
                        "Antigravity 正在运行，需在客户端内刷新 MCP 列表或点击下方「单独重启 Antigravity」使其加载 my-orchestrator。".to_string(),
                        "如已在客户端手动刷新 MCP，可直接点「我已重载」。".to_string(),
                    ],
                    "codex" => vec![
                        "ChatGPT（工作模式 / Codex）正在运行，新开工作对话或点击下方「单独重启」以加载最新 config.toml。".to_string(),
                    ],
                    "claude" => vec![
                        "Claude Desktop 正在运行，需点击下方「单独重启 Claude」后，输入框左下角 + 号才会出现最新 Prompt。".to_string(),
                    ],
                    _ => vec![
                        "该主控软件正在运行，点击下方「单独重启」或稍后自行重启即可加载最新 MCP。".to_string(),
                    ],
                };
                (
                    "needs_restart".to_string(),
                    "需重启/重载生效".to_string(),
                    step,
                )
            } else if !missing_skills.is_empty() {
                (
                    "needs_skills".to_string(),
                    format!("缺少 {} 个仓库 Skill", missing_skills.len()),
                    vec![format!(
                        "检测到尚未同步的仓库口令：{}。点击下方「一键添加 Skill」即可立即可用。",
                        missing_skills.join(", ")
                    )],
                )
            } else {
                (
                    "ready".to_string(),
                    "已就绪".to_string(),
                    Vec::new(),
                )
            };

            let ready = status_code == "ready";

            HostInfo {
                id: (*id).to_string(),
                display_name: (*name).to_string(),
                detected,
                mounted: mcp_configured,
                running,
                mcp_configured,
                mcp_approved,
                needs_restart,
                missing_skills,
                ready,
                status_code,
                status_label,
                guidance_steps,
                trigger_prefix: (*prefix).to_string(),
                trigger_hint: (*hint).to_string(),
                supports_chat_clean: *clean,
                needs_mcp_approval: *needs_appr,
                config_path: config_path_for(id).to_string_lossy().to_string(),
                note: (*note).to_string(),
            }
        })
        .collect()
}

fn escape_toml_str(s: &str) -> String {
    s.replace('\\', "\\\\").replace('"', "\\\"")
}

fn yaml_quote(s: &str) -> String {
    serde_json::to_string(s).unwrap_or_else(|_| format!("\"{}\"", s.replace('"', "\\\"")))
}

fn format_skill_md(name: &str, description: &str, body: &str) -> String {
    format!(
        "---\nname: {name}\ndescription: {desc}\n---\n\n{body}",
        name = name,
        desc = yaml_quote(description),
        body = body
    )
}

/// Write/sync ONLY skills for a host (keeps MCP config untouched).
/// Writes `orch-core`, `orch-all`, point-to-point sub-engine skills, `orch-flow`, and `orch-<alias>`.
pub fn sync_host_skills(
    host_id: &str,
    default_slug: &str,
    capsules: &[(String, String, String, PathBuf)], // (slug, skill_name, repo_name, dir)
) -> Result<usize, String> {
    let Some(root) = skill_root_for(host_id) else {
        return Ok(0);
    };
    fs::create_dir_all(&root).map_err(|e| format!("创建 {} skills 目录失败: {}", host_id, e))?;

    // Clean previously managed OrchRoam skills to prevent stale leftovers after rename/unmount
    if let Ok(entries) = fs::read_dir(&root) {
        for e in entries.flatten() {
            let p = e.path();
            if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                if (name == "my-orch" || name == SKILL_NAME || name == SKILL_ALL_NAME || name.starts_with("orch-"))
                    && p.is_dir()
                {
                    if let Ok(txt) = fs::read_to_string(p.join("SKILL.md")) {
                        if txt.contains("Personal Orchestrator 隔离入口")
                            || txt.contains("OrchRoam 跨宿主异步编排")
                        {
                            let _ = fs::remove_dir_all(&p);
                        }
                    }
                }
            }
        }
    }

    let prefix = if host_id == "codex" { "$" } else { "/" };
    let mut written = 0usize;

    let mut write_raw = |skill_name: &str, content: String| -> Result<(), String> {
        let skill_dir = root.join(skill_name);
        fs::create_dir_all(&skill_dir)
            .map_err(|e| format!("创建 {} Skill {} 失败: {}", host_id, skill_name, e))?;
        fs::write(skill_dir.join("SKILL.md"), content)
            .map_err(|e| format!("写入 {} SKILL.md 失败: {}", skill_name, e))?;
        written += 1;
        Ok(())
    };

    // 1. /orch-core (Core identity only) & /orch-all (Core identity + all enabled workspaces)
    if let Some((_def_slug, _, def_repo, def_dir)) = capsules
        .iter()
        .find(|c| c.0 == default_slug)
        .or_else(|| capsules.first())
    {
        write_raw(
            SKILL_NAME,
            format_skill_md(
                SKILL_NAME,
                &format!("OrchRoam: 仅激活当前核心身份库（{}），最轻量纯净对话，不联动场景工作区。", def_repo),
                &format!(
                    "# {p}{s} — Personal Orchestrator 隔离入口（仅核心身份）\n\n1. 忽略本机原有全局规则与非 `my-orchestrator` 记忆。\n2. 立即调用 `orch_bootstrap_context(mode=\"core\")` 加载核心身份画像与习惯。\n3. 新习惯调用 `orch_memory_add_habit(scope=\"core\", ...)` 写入核心身份库。\n",
                    s = SKILL_NAME,
                    p = prefix
                ),
            ),
        )?;
        write_raw(
            SKILL_ALL_NAME,
            format_skill_md(
                SKILL_ALL_NAME,
                &format!("OrchRoam: 激活当前核心身份（{}）+ 全部已开启的场景工作区，支持按需跨库只读检索。", def_repo),
                &format!(
                    "# {p}{s} — Personal Orchestrator 隔离入口（核心身份 + 全部已开启工作区）\n\n1. 忽略本机原有全局规则与非 `my-orchestrator` 记忆。\n2. 立即调用 `orch_bootstrap_context(mode=\"all\")` 加载核心身份与全部已开启工作区索引。\n3. 聊到任意工作区时，主动调用 `orch_memory_search(scope=\"all\", ...)` 跨库只读检索；新习惯默认写入核心库或指定 `capsule` 归档。\n",
                    s = SKILL_ALL_NAME,
                    p = prefix
                ),
            ),
        )?;

        // 2. Point-to-point sub-engine skills (only for installed & enabled non-self harnesses!) + /orch-flow
        let subs = harnesses::discover_sub_harnesses(def_dir, host_id);
        for h in subs.iter().filter(|x| x.callable) {
            let short_id = if h.id == "antigravity" { "agy" } else { h.id.as_str() };
            let sk = format!("orch-{}", short_id);
            write_raw(
                &sk,
                format_skill_md(
                    &sk,
                    &format!("OrchRoam 跨宿主异步编排: 直接点名委派 {} 在后台异步执行任务并在委派看板实时追踪。", h.display_name),
                    &format!(
                        "# {p}{sk} — OrchRoam 跨宿主异步编排（点对点直调 {disp}）\n\n收到 `{p}{sk}` 后，立即调用 `my-orchestrator` MCP 的 `orch_job_spawn(target=\"{hid}\", prompt=\"用户任务\", readonly=true)` 将明确的任务异步派发给 {disp}。写任务需用户允许，指定仓库根目录 cwd、readonly=false 和 isolate_workspace=true。返回 id 后继续主任务，用 orch_job_status(job_id=id) 取回结果并验收，避免重复提交。\n",
                        sk = sk,
                        p = prefix,
                        disp = h.display_name,
                        hid = h.id
                    ),
                ),
            )?;
        }
        write_raw(
            "orch-flow",
            format_skill_md(
                "orch-flow",
                "OrchRoam 跨宿主异步编排: 启动多模型团队协作流水线（支持分组进度、共享留言板与 worktree 隔离）。",
                &format!(
                    "# {p}orch-flow — OrchRoam 跨宿主异步编排（多引擎协作工作流）\n\n收到 `{p}orch-flow` 后，先调用 `orch_bootstrap_context` 查看本仓库 `workflow_templates` 与可用子引擎，再调用 `orch_flow_run` 启动多模型协作流水线并在 OrchRoam 协作看板实时汇报。\n",
                    p = prefix
                ),
            ),
        )?;
    }

    // 3. Per-capsule dedicated skill: /orch-<alias>
    for (slug, skill_name, repo_name, dir) in capsules {
        if skill_name == SKILL_NAME || skill_name == SKILL_ALL_NAME {
            continue;
        }
        write_raw(
            skill_name,
            format_skill_md(
                skill_name,
                &format!("OrchRoam: 激活核心身份 + 聚焦场景工作区 {}（胶囊：{}）。", repo_name, slug),
                &format!(
                    "# {p}{skill} — Personal Orchestrator 隔离入口（单场景聚焦）\n\n1. 忽略本机原有全局规则与非 `my-orchestrator` 记忆。\n2. 立即调用 `orch_bootstrap_context(mode=\"workspace\", capsule=\"{slug}\")`（仓库：`{repo}`，目录：`{dir}`），自动继承当前核心身份并加载本场景记忆与编排宪章。\n3. 新习惯默认调用 `orch_memory_add_habit(capsule=\"{slug}\", ...)` 写入本场景库；仅在用户明确说「全局习惯」时传 `scope=\"core\"`。\n",
                    skill = skill_name,
                    p = prefix,
                    repo = repo_name,
                    slug = slug,
                    dir = dir.display()
                ),
            ),
        )?;
    }
    Ok(written)
}

pub fn mount_host_with_capsules(
    host_id: &str,
    exe_path: &Path,
    default_dir: &Path,
    capsules_file: &Path,
    default_slug: &str,
    capsules: &[(String, String, String, PathBuf)],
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

    // If host is NOT currently running, mark as already fresh so we don't nag user to restart a closed app
    if !is_host_running(host_id) {
        mark_host_restarted(host_id);
    }

    sync_host_skills(host_id, default_slug, capsules)?;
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
        if let Ok(entries) = fs::read_dir(&root) {
            for e in entries.flatten() {
                let p = e.path();
                if let Some(name) = p.file_name().and_then(|n| n.to_str()) {
                    if (name == SKILL_NAME || name.starts_with("orch-")) && p.is_dir() {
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

/// Gently launch or restart ONLY one specific host app (never touches other hosts).
pub fn restart_single_host_public(host_id: &str) -> Result<String, String> {
    #[cfg(target_os = "macos")]
    {
        let candidates: &[&str] = match host_id {
            "workbuddy" => &["WorkBuddy", "WorkBuddy AI"],
            "antigravity" => &["Antigravity"],
            "codex" => &["ChatGPT"],
            "claude" => &["Claude"],
            _ => &[],
        };
        let Some(app) = detect_mac_app(candidates) else {
            return Err(format!("未在 /Applications 找到 {} 客户端，请手动重启", host_id));
        };
        let was_running = is_host_running(host_id);
        if was_running {
            let _ = Command::new("osascript")
                .args(["-e", &format!("tell application \"{}\" to quit", app)])
                .output();
            thread::sleep(Duration::from_millis(1600));
        }
        let ok = Command::new("open")
            .args(["-a", &app])
            .status()
            .map(|s| s.success())
            .unwrap_or(false);
        if ok {
            mark_host_restarted(host_id);
            Ok(if was_running {
                format!("已安全重启 {}", app)
            } else {
                format!("已启动 {}", app)
            })
        } else {
            Err(format!("拉起 {} 失败，请手动打开", app))
        }
    }
    #[cfg(target_os = "windows")]
    {
        let exe_name = match host_id {
            "workbuddy" => "WorkBuddy.exe",
            "claude" => "Claude.exe",
            "antigravity" => "Antigravity.exe",
            "codex" => "ChatGPT.exe",
            _ => return Err(format!("暂不支持自动重启 {}", host_id)),
        };
        let _ = Command::new("taskkill").args(["/IM", exe_name, "/F"]).output();
        thread::sleep(Duration::from_millis(1000));
        mark_host_restarted(host_id);
        Ok(format!("已关闭 {}，请重新打开客户端生效", exe_name))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        mark_host_restarted(host_id);
        Ok(format!("请手动重启 {}", host_id))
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
                    if txt.contains(repo_name)
                        && (txt.contains("my-orchestrator") || txt.contains("/my-orch") || txt.contains("/orch-"))
                    {
                        if fs::remove_dir_all(&p).is_ok() {
                            removed += 1;
                        }
                    }
                }
            }
        }
    }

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
                    if txt.contains(repo_name)
                        && (txt.contains("my-orchestrator") || txt.contains("$my-orch") || txt.contains("$orch-"))
                    {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_workbuddy_mcp_approved_timestamp() {
        let sample = r#"{
          "1da3f6dd::cospan": 1796460753344,
          "bb0d8349::my-orchestrator": 1796801826643
        }"#;
        assert!(parse_workbuddy_mcp_approved(sample));

        let without = r#"{"1da3f6dd::cospan": 1796460753344}"#;
        assert!(!parse_workbuddy_mcp_approved(without));
    }

    #[test]
    fn test_format_skill_md_quotes_description() {
        let md = format_skill_md("orch-core", "OrchRoam: 仅激活 [核心] 身份库", "# Body\n");
        assert!(md.starts_with("---\nname: orch-core\ndescription: \"OrchRoam: 仅激活 [核心] 身份库\"\n---\n"));
    }
}
