use crate::hosts;
use crate::roam_ops::{home_dir, SERVER_KEY};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const CLOUD_EXT_MARKER: &str = "<!-- ORCHROAM-CLOUD-EXT -->";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillItem {
    pub name: String,
    pub description: String,
    pub scope: String, // "cloud" | "local"
    pub source_host: String,
    pub hosts: Vec<String>, // hosts where this skill is currently enabled
    pub safety_status: String, // "safe" | "warning"
    pub safety_notes: Vec<String>,
    pub content_preview: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct McpExtItem {
    pub name: String,
    pub command: String,
    #[serde(default)]
    pub args: Vec<String>,
    #[serde(default)]
    pub env: HashMap<String, String>,
    #[serde(default)]
    pub scope: String, // "cloud" | "local"
    #[serde(default)]
    pub source_host: String,
    #[serde(default)]
    pub hosts: Vec<String>,
    #[serde(default)]
    pub safety_status: String,
    #[serde(default)]
    pub safety_notes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PromptExtItem {
    pub id: String,
    pub title: String,
    pub content: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub scope: String, // "cloud" | "local"
    #[serde(default)]
    pub target_host: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PluginExtItem {
    pub id: String,
    pub name: String,
    pub host: String,
    #[serde(default)]
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub source_url: String,
    #[serde(default)]
    pub install_cmd: String,
    #[serde(default = "default_true")]
    pub enabled: bool,
    #[serde(default)]
    pub installed_locally: bool,
    #[serde(default)]
    pub scope: String, // "cloud" | "local"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExtensionsSnapshot {
    pub cloud_skills: Vec<SkillItem>,
    pub local_skills: Vec<SkillItem>,
    pub cloud_mcps: Vec<McpExtItem>,
    pub local_mcps: Vec<McpExtItem>,
    pub cloud_prompts: Vec<PromptExtItem>,
    pub local_prompts: Vec<PromptExtItem>,
    pub cloud_plugins: Vec<PluginExtItem>,
    pub local_plugins: Vec<PluginExtItem>,
}

fn default_true() -> bool {
    true
}

/// Local static security scanner for Skills & MCP commands (inspired by cc-haha).
pub fn scan_safety(text: &str) -> (String, Vec<String>) {
    let lower = text.to_lowercase();
    let mut notes = Vec::new();
    let checks: &[(&str, &str)] = &[
        ("curl ", "包含外部网络请求命令 (curl)"),
        ("| sh", "包含管道远程脚本执行 (| sh)"),
        ("| bash", "包含管道远程脚本执行 (| bash)"),
        ("rm -rf /", "包含高危根目录删除指令"),
        (".ssh/", "涉及 SSH 私钥目录访问"),
        ("find-generic-password", "涉及系统钥匙串凭据读取"),
        ("eval $(", "包含动态 shell eval 执行"),
    ];
    for (pat, msg) in checks {
        if lower.contains(pat) {
            notes.push((*msg).to_string());
        }
    }
    if notes.is_empty() {
        ("safe".to_string(), notes)
    } else {
        ("warning".to_string(), notes)
    }
}

fn extract_skill_desc(md: &str) -> String {
    for line in md.lines().take(15) {
        let t = line.trim();
        if let Some(rest) = t.strip_prefix("description:") {
            return rest.trim().trim_matches('"').trim_matches('\'').to_string();
        }
    }
    md.lines()
        .map(|l| l.trim())
        .find(|l| !l.is_empty() && !l.starts_with("---") && !l.starts_with('#'))
        .unwrap_or("自定义 Skill")
        .chars()
        .take(120)
        .collect()
}

fn ext_dir(capsule_dir: &Path) -> PathBuf {
    capsule_dir.join("extensions")
}

fn read_json_or<T: serde::de::DeserializeOwned + Default>(p: &Path) -> T {
    fs::read_to_string(p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn write_json_pretty<T: Serialize>(p: &Path, val: &T) -> Result<(), String> {
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let body = serde_json::to_string_pretty(val).map_err(|e| e.to_string())? + "\n";
    fs::write(p, body).map_err(|e| format!("写入 {} 失败: {}", p.display(), e))
}

fn installed_hosts_for_skill(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    for hid in ["workbuddy", "antigravity", "codex"] {
        if let Some(root) = hosts::skill_root_for(hid) {
            if root.join(name).join("SKILL.md").is_file() {
                out.push(hid.to_string());
            }
        }
    }
    out
}

fn installed_hosts_for_mcp(name: &str) -> Vec<String> {
    let mut out = Vec::new();
    for hid in hosts::all_host_ids() {
        let cfg = hosts::config_path_for(hid);
        let Ok(raw) = fs::read_to_string(&cfg) else {
            continue;
        };
        if hid == "codex" {
            if raw.contains(&format!("[mcp_servers.{}]", name)) {
                out.push(hid.to_string());
            }
        } else if let Ok(v) = serde_json::from_str::<Value>(&raw) {
            if v.get("mcpServers").and_then(|m| m.get(name)).is_some() {
                out.push(hid.to_string());
            }
        }
    }
    out
}

fn scan_local_plugins_all() -> Vec<PluginExtItem> {
    let mut out = Vec::new();
    let plugin_roots = [
        ("antigravity", home_dir().join(".gemini/config/plugins")),
        ("claude", home_dir().join(".claude/plugins")),
    ];
    for (host, root) in plugin_roots {
        if !root.is_dir() {
            continue;
        }
        if let Ok(entries) = fs::read_dir(&root) {
            for e in entries.flatten() {
                let p = e.path();
                if !p.is_dir() {
                    continue;
                }
                let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                if name.is_empty() || name.starts_with('.') {
                    continue;
                }
                let manifest = p.join("plugin.json");
                let (ver, desc) = if let Ok(raw) = fs::read_to_string(&manifest) {
                    if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                        (
                            v.get("version").and_then(|x| x.as_str()).unwrap_or("local").to_string(),
                            v.get("description").and_then(|x| x.as_str()).unwrap_or("").to_string(),
                        )
                    } else {
                        ("local".to_string(), String::new())
                    }
                } else {
                    ("local".to_string(), String::new())
                };
                out.push(PluginExtItem {
                    id: format!("{}:{}", host, name),
                    name,
                    host: host.to_string(),
                    version: ver,
                    description: desc,
                    source_url: String::new(),
                    install_cmd: String::new(),
                    enabled: !p.join(".disabled").is_file(),
                    installed_locally: true,
                    scope: "local".to_string(),
                });
            }
        }
    }
    out
}

pub fn list_extensions(capsule_dir: &Path) -> ExtensionsSnapshot {
    let ed = ext_dir(capsule_dir);

    // 1. Cloud Skills
    let mut cloud_skills = Vec::new();
    let skills_root = ed.join("skills");
    if let Ok(entries) = fs::read_dir(&skills_root) {
        for e in entries.flatten() {
            let p = e.path();
            if !p.is_dir() {
                continue;
            }
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            let md = fs::read_to_string(p.join("SKILL.md")).unwrap_or_default();
            let (st, notes) = scan_safety(&md);
            cloud_skills.push(SkillItem {
                name: name.clone(),
                description: extract_skill_desc(&md),
                scope: "cloud".to_string(),
                source_host: "cloud".to_string(),
                hosts: installed_hosts_for_skill(&name),
                safety_status: st,
                safety_notes: notes,
                content_preview: md.chars().take(240).collect(),
            });
        }
    }
    cloud_skills.sort_by(|a, b| a.name.cmp(&b.name));

    // 2. Local Skills (across workbuddy / antigravity / codex, excluding orch-* managed skills)
    let mut local_map: HashMap<String, SkillItem> = HashMap::new();
    for hid in ["workbuddy", "antigravity", "codex"] {
        let Some(root) = hosts::skill_root_for(hid) else {
            continue;
        };
        let Ok(entries) = fs::read_dir(&root) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            if !p.is_dir() {
                continue;
            }
            let name = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
            if name.is_empty() || name == "my-orch" || name.starts_with("orch-") {
                continue;
            }
            let md = fs::read_to_string(p.join("SKILL.md")).unwrap_or_default();
            if md.contains(CLOUD_EXT_MARKER) || md.contains("Personal Orchestrator 隔离入口") {
                continue;
            }
            if let Some(existing) = local_map.get_mut(&name) {
                if !existing.hosts.contains(&hid.to_string()) {
                    existing.hosts.push(hid.to_string());
                }
            } else {
                let (st, notes) = scan_safety(&md);
                local_map.insert(
                    name.clone(),
                    SkillItem {
                        name,
                        description: extract_skill_desc(&md),
                        scope: "local".to_string(),
                        source_host: hid.to_string(),
                        hosts: vec![hid.to_string()],
                        safety_status: st,
                        safety_notes: notes,
                        content_preview: md.chars().take(240).collect(),
                    },
                );
            }
        }
    }
    let mut local_skills: Vec<SkillItem> = local_map.into_values().collect();
    local_skills.sort_by(|a, b| a.name.cmp(&b.name));

    // 3. Cloud MCPs
    let mut cloud_mcps: Vec<McpExtItem> = read_json_or(&ed.join("mcps.json"));
    for m in &mut cloud_mcps {
        m.scope = "cloud".to_string();
        m.hosts = installed_hosts_for_mcp(&m.name);
        let joined = format!("{} {}", m.command, m.args.join(" "));
        let (st, notes) = scan_safety(&joined);
        m.safety_status = st;
        m.safety_notes = notes;
    }

    // 4. Local MCPs (excluding my-orchestrator & already-in-cloud names)
    let mut local_mcp_map: HashMap<String, McpExtItem> = HashMap::new();
    for hid in ["workbuddy", "antigravity", "claude"] {
        let cfg = hosts::config_path_for(hid);
        let Ok(raw) = fs::read_to_string(&cfg) else {
            continue;
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            continue;
        };
        let Some(servers) = val.get("mcpServers").and_then(|s| s.as_object()) else {
            continue;
        };
        for (name, spec) in servers {
            if name == SERVER_KEY {
                continue;
            }
            if let Some(ex) = local_mcp_map.get_mut(name) {
                if !ex.hosts.contains(&hid.to_string()) {
                    ex.hosts.push(hid.to_string());
                }
            } else {
                let cmd = spec.get("command").and_then(|v| v.as_str()).unwrap_or("").to_string();
                let args: Vec<String> = spec
                    .get("args")
                    .and_then(|v| v.as_array())
                    .map(|a| a.iter().filter_map(|x| x.as_str().map(String::from)).collect())
                    .unwrap_or_default();
                let joined = format!("{} {}", cmd, args.join(" "));
                let (st, notes) = scan_safety(&joined);
                local_mcp_map.insert(
                    name.clone(),
                    McpExtItem {
                        name: name.clone(),
                        command: cmd,
                        args,
                        env: HashMap::new(),
                        scope: "local".to_string(),
                        source_host: hid.to_string(),
                        hosts: vec![hid.to_string()],
                        safety_status: st,
                        safety_notes: notes,
                    },
                );
            }
        }
    }
    let mut local_mcps: Vec<McpExtItem> = local_mcp_map.into_values().collect();
    local_mcps.sort_by(|a, b| a.name.cmp(&b.name));

    // 5. Cloud & Local Prompts
    let mut cloud_prompts: Vec<PromptExtItem> = read_json_or(&ed.join("prompts.json"));
    for p in &mut cloud_prompts {
        p.scope = "cloud".to_string();
    }
    let mut local_prompts = Vec::new();
    for (host, path) in [
        ("antigravity", home_dir().join(".gemini/config/AGENTS.md")),
        ("codex", home_dir().join(".codex/AGENTS.md")),
        ("workbuddy", home_dir().join(".workbuddy/AGENTS.md")),
        ("claude", home_dir().join(".claude/CLAUDE.md")),
    ] {
        if let Ok(content) = fs::read_to_string(&path) {
            if !content.trim().is_empty() {
                local_prompts.push(PromptExtItem {
                    id: format!("local-{}", host),
                    title: format!("{} 全局规则 ({})", host, path.file_name().unwrap_or_default().to_string_lossy()),
                    content,
                    enabled: true,
                    scope: "local".to_string(),
                    target_host: host.to_string(),
                });
            }
        }
    }

    // 6. Cloud & Local Plugins
    let local_plugins = scan_local_plugins_all();
    let mut cloud_plugins: Vec<PluginExtItem> = read_json_or(&ed.join("plugins.json"));
    for cp in &mut cloud_plugins {
        cp.scope = "cloud".to_string();
        cp.installed_locally = local_plugins
            .iter()
            .any(|lp| lp.name.eq_ignore_ascii_case(&cp.name) && lp.host == cp.host);
    }

    ExtensionsSnapshot {
        cloud_skills,
        local_skills,
        cloud_mcps,
        local_mcps,
        cloud_prompts,
        local_prompts,
        cloud_plugins,
        local_plugins,
    }
}

/// Active enabled cloud prompts text for injection into `orch_bootstrap_context`.
pub fn active_cloud_prompts_text(capsule_dir: &Path) -> String {
    let prompts: Vec<PromptExtItem> = read_json_or(&ext_dir(capsule_dir).join("prompts.json"));
    let active: Vec<String> = prompts
        .into_iter()
        .filter(|p| p.enabled && !p.content.trim().is_empty())
        .map(|p| format!("### {}\n{}", p.title, p.content.trim()))
        .collect();
    if active.is_empty() {
        String::new()
    } else {
        format!("## 云端启用提示词\n{}", active.join("\n\n"))
    }
}

pub fn save_cloud_skill(capsule_dir: &Path, name: &str, content: &str) -> Result<String, String> {
    let clean = name.trim().replace('/', "-").replace('\\', "-");
    if clean.is_empty() {
        return Err("Skill 名称不能为空".to_string());
    }
    let dir = ext_dir(capsule_dir).join("skills").join(&clean);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    fs::write(dir.join("SKILL.md"), content).map_err(|e| e.to_string())?;
    Ok(format!("已保存云端 Skill：{}", clean))
}

pub fn import_local_skill_to_cloud(capsule_dir: &Path, host_id: &str, name: &str) -> Result<String, String> {
    let root = hosts::skill_root_for(host_id).ok_or_else(|| "该宿主无本地 Skill 目录".to_string())?;
    let src = root.join(name).join("SKILL.md");
    let content = fs::read_to_string(&src).map_err(|e| format!("读取本地 Skill 失败: {}", e))?;
    save_cloud_skill(capsule_dir, name, &content)?;
    Ok(format!("已将本机 Skill「{}」收入当前云端仓库，随仓库同步！", name))
}

pub fn toggle_cloud_skill_host(capsule_dir: &Path, name: &str, host_id: &str, enabled: bool) -> Result<String, String> {
    let root = hosts::skill_root_for(host_id).ok_or_else(|| format!("{} 不支持本地 Skill 目录", host_id))?;
    let dst_dir = root.join(name);
    if enabled {
        let src = ext_dir(capsule_dir).join("skills").join(name).join("SKILL.md");
        let raw = fs::read_to_string(&src).map_err(|e| format!("读取云端 Skill 失败: {}", e))?;
        fs::create_dir_all(&dst_dir).map_err(|e| e.to_string())?;
        let marked = if raw.contains(CLOUD_EXT_MARKER) {
            raw
        } else {
            format!("{}\n\n{}\n", raw.trim_end(), CLOUD_EXT_MARKER)
        };
        fs::write(dst_dir.join("SKILL.md"), marked).map_err(|e| e.to_string())?;
        Ok(format!("已将云端 Skill「{}」同步至 {}", name, host_id))
    } else {
        if dst_dir.is_dir() {
            let _ = fs::remove_dir_all(&dst_dir);
        }
        Ok(format!("已从 {} 移除 Skill「{}」", host_id, name))
    }
}

pub fn delete_cloud_skill(capsule_dir: &Path, name: &str) -> Result<String, String> {
    for hid in ["workbuddy", "antigravity", "codex"] {
        let _ = toggle_cloud_skill_host(capsule_dir, name, hid, false);
    }
    let dir = ext_dir(capsule_dir).join("skills").join(name);
    if dir.exists() {
        let _ = fs::remove_dir_all(&dir);
    }
    Ok(format!("已删除云端 Skill「{}」", name))
}

pub fn save_cloud_mcp(capsule_dir: &Path, mut entry: McpExtItem) -> Result<String, String> {
    entry.name = entry.name.trim().to_string();
    if entry.name.is_empty() || entry.command.trim().is_empty() {
        return Err("MCP 名称和启动命令不能为空".to_string());
    }
    if entry.name == SERVER_KEY {
        return Err("不可覆盖内置核心 MCP my-orchestrator".to_string());
    }
    let p = ext_dir(capsule_dir).join("mcps.json");
    let mut list: Vec<McpExtItem> = read_json_or(&p);
    if let Some(pos) = list.iter().position(|x| x.name == entry.name) {
        list[pos] = entry.clone();
    } else {
        list.push(entry.clone());
    }
    write_json_pretty(&p, &list)?;
    Ok(format!("已保存云端 MCP：{}", entry.name))
}

pub fn import_local_mcp_to_cloud(capsule_dir: &Path, host_id: &str, name: &str) -> Result<String, String> {
    let snap = list_extensions(capsule_dir);
    let item = snap
        .local_mcps
        .into_iter()
        .find(|m| m.name == name && (m.source_host == host_id || m.hosts.iter().any(|h| h == host_id)))
        .ok_or_else(|| format!("未在本机找到 MCP '{}'", name))?;
    save_cloud_mcp(capsule_dir, item)?;
    Ok(format!("已将本机 MCP「{}」收入云端仓库！", name))
}

pub fn toggle_cloud_mcp_host(capsule_dir: &Path, name: &str, host_id: &str, enabled: bool) -> Result<String, String> {
    if host_id == "codex" {
        return Err("Codex TOML 扩展 MCP 同步将在后续版本支持，目前支持 WorkBuddy / Antigravity / Claude Desktop".to_string());
    }
    let cfg_path = hosts::config_path_for(host_id);
    if let Some(parent) = cfg_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    let mut data: Value = fs::read_to_string(&cfg_path)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({}));
    if !data.is_object() {
        data = json!({});
    }
    let obj = data.as_object_mut().unwrap();
    if !obj.contains_key("mcpServers") || !obj["mcpServers"].is_object() {
        obj.insert("mcpServers".to_string(), json!({}));
    }
    let servers = obj.get_mut("mcpServers").unwrap().as_object_mut().unwrap();

    if enabled {
        let list: Vec<McpExtItem> = read_json_or(&ext_dir(capsule_dir).join("mcps.json"));
        let item = list
            .into_iter()
            .find(|x| x.name == name)
            .ok_or_else(|| format!("未在云端找到 MCP '{}'", name))?;
        let mut spec = json!({
            "command": item.command,
            "args": item.args,
            "_orchroam_cloud": true
        });
        if !item.env.is_empty() {
            spec["env"] = json!(item.env);
        }
        if host_id == "workbuddy" {
            spec["type"] = json!("stdio");
        }
        servers.insert(name.to_string(), spec);
    } else {
        servers.remove(name);
    }
    let pretty = serde_json::to_string_pretty(&data).map_err(|e| e.to_string())? + "\n";
    fs::write(&cfg_path, pretty).map_err(|e| e.to_string())?;
    Ok(format!(
        "已{} {} 的 MCP「{}」",
        if enabled { "同步至" } else { "卸载" },
        host_id,
        name
    ))
}

pub fn delete_cloud_mcp(capsule_dir: &Path, name: &str) -> Result<String, String> {
    for hid in ["workbuddy", "antigravity", "claude"] {
        let _ = toggle_cloud_mcp_host(capsule_dir, name, hid, false);
    }
    let p = ext_dir(capsule_dir).join("mcps.json");
    let mut list: Vec<McpExtItem> = read_json_or(&p);
    list.retain(|x| x.name != name);
    write_json_pretty(&p, &list)?;
    Ok(format!("已删除云端 MCP「{}」", name))
}

pub fn save_cloud_prompt(capsule_dir: &Path, mut entry: PromptExtItem) -> Result<String, String> {
    if entry.title.trim().is_empty() || entry.content.trim().is_empty() {
        return Err("提示词标题与内容不能为空".to_string());
    }
    if entry.id.trim().is_empty() {
        entry.id = format!("p-{}", chrono::Utc::now().timestamp_millis());
    }
    let p = ext_dir(capsule_dir).join("prompts.json");
    let mut list: Vec<PromptExtItem> = read_json_or(&p);
    if let Some(pos) = list.iter().position(|x| x.id == entry.id) {
        list[pos] = entry.clone();
    } else {
        list.push(entry.clone());
    }
    write_json_pretty(&p, &list)?;
    Ok(format!("已保存云端提示词「{}」", entry.title))
}

pub fn toggle_cloud_prompt(capsule_dir: &Path, id: &str, enabled: bool) -> Result<String, String> {
    let p = ext_dir(capsule_dir).join("prompts.json");
    let mut list: Vec<PromptExtItem> = read_json_or(&p);
    if let Some(item) = list.iter_mut().find(|x| x.id == id) {
        item.enabled = enabled;
    }
    write_json_pretty(&p, &list)?;
    Ok(format!("已{}该云端提示词", if enabled { "启用" } else { "停用" }))
}

pub fn delete_cloud_prompt(capsule_dir: &Path, id: &str) -> Result<String, String> {
    let p = ext_dir(capsule_dir).join("prompts.json");
    let mut list: Vec<PromptExtItem> = read_json_or(&p);
    list.retain(|x| x.id != id);
    write_json_pretty(&p, &list)?;
    Ok("已删除云端提示词".to_string())
}

pub fn save_cloud_plugin(capsule_dir: &Path, mut entry: PluginExtItem) -> Result<String, String> {
    if entry.name.trim().is_empty() {
        return Err("插件名称不能为空".to_string());
    }
    if entry.id.trim().is_empty() {
        entry.id = format!("{}:{}", entry.host, entry.name);
    }
    let p = ext_dir(capsule_dir).join("plugins.json");
    let mut list: Vec<PluginExtItem> = read_json_or(&p);
    if let Some(pos) = list.iter().position(|x| x.id == entry.id) {
        list[pos] = entry.clone();
    } else {
        list.push(entry.clone());
    }
    write_json_pretty(&p, &list)?;
    Ok(format!("已将插件「{}」加入云端漫游清单", entry.name))
}

pub fn delete_cloud_plugin(capsule_dir: &Path, id: &str) -> Result<String, String> {
    let p = ext_dir(capsule_dir).join("plugins.json");
    let mut list: Vec<PluginExtItem> = read_json_or(&p);
    list.retain(|x| x.id != id);
    write_json_pretty(&p, &list)?;
    Ok("已从云端插件清单移除".to_string())
}

pub fn run_plugin_install_cmd(install_cmd: &str) -> Result<String, String> {
    let cmd = install_cmd.trim();
    if cmd.is_empty() {
        return Err("该插件未配置安装命令".to_string());
    }
    #[cfg(target_os = "windows")]
    let out = Command::new("cmd").args(["/C", cmd]).output();
    #[cfg(not(target_os = "windows"))]
    let out = Command::new("/bin/sh").args(["-c", cmd]).output();
    match out {
        Ok(o) if o.status.success() => Ok("插件安装命令执行成功！".to_string()),
        Ok(o) => Err(format!("安装失败：{}", String::from_utf8_lossy(&o.stderr))),
        Err(e) => Err(format!("无法执行安装命令：{}", e)),
    }
}

/// Remove all cloud-injected skills & MCPs across hosts on zero-residue logout.
pub fn unmount_all_cloud_extensions() {
    for hid in ["workbuddy", "antigravity", "codex"] {
        if let Some(root) = hosts::skill_root_for(hid) {
            if let Ok(entries) = fs::read_dir(&root) {
                for e in entries.flatten() {
                    let p = e.path();
                    if p.is_dir() {
                        if let Ok(txt) = fs::read_to_string(p.join("SKILL.md")) {
                            if txt.contains(CLOUD_EXT_MARKER) {
                                let _ = fs::remove_dir_all(&p);
                            }
                        }
                    }
                }
            }
        }
    }
    for hid in ["workbuddy", "antigravity", "claude"] {
        let cfg = hosts::config_path_for(hid);
        if let Ok(raw) = fs::read_to_string(&cfg) {
            if let Ok(mut val) = serde_json::from_str::<Value>(&raw) {
                if let Some(servers) = val.get_mut("mcpServers").and_then(|s| s.as_object_mut()) {
                    servers.retain(|_, v| v.get("_orchroam_cloud").and_then(|b| b.as_bool()) != Some(true));
                }
                if let Ok(pretty) = serde_json::to_string_pretty(&val) {
                    let _ = fs::write(&cfg, pretty + "\n");
                }
            }
        }
    }
}

/// Toggle any Skill (cloud or local-only) on a target host without forcing cloud import first.
pub fn toggle_any_skill_host(
    capsule_dir: &Path,
    name: &str,
    host_id: &str,
    enabled: bool,
) -> Result<String, String> {
    let cloud_md = ext_dir(capsule_dir).join("skills").join(name).join("SKILL.md");
    if cloud_md.is_file() {
        return toggle_cloud_skill_host(capsule_dir, name, host_id, enabled);
    }
    let dst_root = hosts::skill_root_for(host_id)
        .ok_or_else(|| format!("{} 不支持本地 Skill 目录", host_id))?;
    let dst_dir = dst_root.join(name);
    if !enabled {
        if dst_dir.is_dir() {
            let _ = fs::remove_dir_all(&dst_dir);
        }
        return Ok(format!("已从 {} 移除 Skill「{}」", host_id, name));
    }
    // Find an existing local copy from another host
    for src_h in ["antigravity", "workbuddy", "codex"] {
        if let Some(src_root) = hosts::skill_root_for(src_h) {
            let src_md = src_root.join(name).join("SKILL.md");
            if src_md.is_file() {
                let raw = fs::read_to_string(&src_md).map_err(|e| e.to_string())?;
                fs::create_dir_all(&dst_dir).map_err(|e| e.to_string())?;
                fs::write(dst_dir.join("SKILL.md"), raw).map_err(|e| e.to_string())?;
                return Ok(format!("已将本机 Skill「{}」同步至 {}", name, host_id));
            }
        }
    }
    Err(format!("未找到 Skill「{}」的源文件", name))
}

/// Toggle any MCP server (cloud or local-only) on a target host.
pub fn toggle_any_mcp_host(
    capsule_dir: &Path,
    name: &str,
    host_id: &str,
    enabled: bool,
) -> Result<String, String> {
    let cloud_list: Vec<McpExtItem> = read_json_or(&ext_dir(capsule_dir).join("mcps.json"));
    if cloud_list.iter().any(|m| m.name == name) {
        return toggle_cloud_mcp_host(capsule_dir, name, host_id, enabled);
    }
    if host_id == "codex" {
        return Err("Codex 使用 TOML 配置，暂请手动编辑 ~/.codex/config.toml".to_string());
    }
    let dst_cfg = hosts::config_path_for(host_id);
    if !enabled {
        let mut root_val: Value = fs::read_to_string(&dst_cfg)
            .ok()
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_else(|| json!({"mcpServers": {}}));
        if let Some(servers) = root_val.get_mut("mcpServers").and_then(|s| s.as_object_mut()) {
            servers.remove(name);
        }
        if let Some(p) = dst_cfg.parent() {
            let _ = fs::create_dir_all(p);
        }
        fs::write(&dst_cfg, serde_json::to_string_pretty(&root_val).unwrap_or_default() + "\n")
            .map_err(|e| e.to_string())?;
        return Ok(format!("已从 {} 移除 MCP「{}」", host_id, name));
    }
    // Locate MCP entry from any host
    let mut found_entry: Option<Value> = None;
    for src_h in ["workbuddy", "antigravity", "claude"] {
        let cfg = hosts::config_path_for(src_h);
        if let Ok(raw) = fs::read_to_string(&cfg) {
            if let Ok(v) = serde_json::from_str::<Value>(&raw) {
                if let Some(entry) = v.get("mcpServers").and_then(|m| m.get(name)) {
                    found_entry = Some(entry.clone());
                    break;
                }
            }
        }
    }
    let Some(entry) = found_entry else {
        return Err(format!("未找到 MCP「{}」的本机定义", name));
    };
    let mut root_val: Value = fs::read_to_string(&dst_cfg)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_else(|| json!({"mcpServers": {}}));
    if root_val.get("mcpServers").and_then(|s| s.as_object()).is_none() {
        root_val["mcpServers"] = json!({});
    }
    if let Some(servers) = root_val.get_mut("mcpServers").and_then(|s| s.as_object_mut()) {
        servers.insert(name.to_string(), entry);
    }
    if let Some(p) = dst_cfg.parent() {
        let _ = fs::create_dir_all(p);
    }
    fs::write(&dst_cfg, serde_json::to_string_pretty(&root_val).unwrap_or_default() + "\n")
        .map_err(|e| e.to_string())?;
    Ok(format!("已将本机 MCP「{}」同步至 {}", name, host_id))
}

pub fn local_prompt_path_for(host_id: &str) -> PathBuf {
    match host_id {
        "antigravity" => home_dir().join(".gemini/config/AGENTS.md"),
        "workbuddy" => home_dir().join(".workbuddy/USER.md"),
        "codex" => home_dir().join(".codex/AGENTS.md"),
        "claude" => home_dir().join(".claude/CLAUDE.md"),
        _ => home_dir().join(".gemini/config/AGENTS.md"),
    }
}

pub fn save_local_prompt_file(host_id: &str, content: &str) -> Result<String, String> {
    let p = local_prompt_path_for(host_id);
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    fs::write(&p, content).map_err(|e| format!("写入 {} 失败: {}", p.display(), e))?;
    Ok(format!("已写入 {}", p.display()))
}
