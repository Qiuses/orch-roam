use crate::api_vault;
use crate::github_api;
use crate::harnesses::{discover_sub_harnesses, SubHarnessInfo};
use crate::hosts::{self, HostInfo};
use crate::memory_store;
use crate::orchestration;
use arboard::Clipboard;
use chrono::{DateTime, Local, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

pub const SERVER_KEY: &str = "my-orchestrator";
pub const SKILL_NAME: &str = "orch-core";
pub const SKILL_ALL_NAME: &str = "orch-all";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapsuleRecord {
    pub slug: String,
    pub skill: String,
    #[serde(default)]
    pub skill_alias: String,
    pub repo_name: String,
    pub repo_url: String,
    pub dir: String,
    #[serde(default)]
    pub account_id: String,
    #[serde(default)]
    pub owner_user: String,
    #[serde(default = "default_true_bool")]
    pub enabled_in_all: bool,
}

fn default_true_bool() -> bool {
    true
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapsulesRegistry {
    pub default_slug: String,
    pub capsules: Vec<CapsuleRecord>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CapsuleView {
    pub slug: String,
    pub skill_name: String,
    pub skill_alias: String,
    pub skill_command: String,
    pub repo_name: String,
    pub repo_url: String,
    pub dir: String,
    pub account_id: String,
    pub owner_user: String,
    pub role: String,
    pub template: String,
    pub summary_line: String,
    pub preset: String,
    pub size_human: String,
    pub dirty_count: usize,
    pub is_default: bool,
    pub enabled_in_all: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AccountView {
    pub id: String,
    pub username: String,
    pub auth_type: String,
    pub repo_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SkillConflictInfo {
    pub existing_slug: String,
    pub existing_repo_name: String,
    pub existing_owner: String,
    pub existing_alias: String,
    pub incoming_repo_url: String,
    pub incoming_repo_name: String,
    pub incoming_owner: String,
    pub incoming_alias: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppendCapsulesResult {
    pub ok: bool,
    pub message: String,
    pub conflicts: Vec<SkillConflictInfo>,
    pub added_count: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionMeta {
    pub repo_url: String,
    pub repo_name: String,
    pub guest_dir: String,
    pub started_at_ms: i64,
    pub started_at_iso: String,
    pub login_completed: bool,
    #[serde(default)]
    pub mounted_hosts: Vec<String>,
    #[serde(default)]
    pub github_user: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AppStatus {
    pub onboarded: bool,
    pub mounted: bool,
    pub login_completed: bool,
    pub github_user: String,
    pub accounts: Vec<AccountView>,
    pub hosts: Vec<HostInfo>,
    pub mounted_hosts: Vec<String>,
    pub capsules: Vec<CapsuleView>,
    pub needs_workbuddy_approval: bool,
    pub repo_name: String,
    pub repo_url: String,
    pub repo_size_bytes: u64,
    pub repo_size_human: String,
    pub started_at_ms: i64,
    pub started_at_iso: String,
    pub guest_dir: String,
    pub mcp_path: String,
    pub skill_installed: bool,
    pub skill_command: String,
    pub mcp_approved: bool,
    pub workbuddy_detected: bool,
    pub workbuddy_name: String,
    pub has_git: bool,
    pub has_agy: bool,
    pub has_codex: bool,
    pub sub_harnesses: Vec<SubHarnessInfo>,
    pub has_in_memory_token: bool,
    pub remembered_accounts: Vec<String>,
    pub unregistered_workspace: bool,
    pub legacy_workspace: bool,
    pub dirty_files: Vec<String>,
    pub platform: String,
}

#[derive(Debug, Serialize, Deserialize)]
pub struct ActionResult {
    pub ok: bool,
    pub message: String,
    pub detail: String,
}

pub fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

pub fn workbuddy_dir() -> PathBuf {
    home_dir().join(".workbuddy")
}

pub fn mcp_json_path() -> PathBuf {
    workbuddy_dir().join("mcp.json")
}

pub fn skill_dir_path() -> PathBuf {
    workbuddy_dir().join("skills").join(SKILL_NAME)
}

pub fn legacy_root() -> PathBuf {
    std::env::temp_dir().join("my-orch-guest")
}

fn data_dir() -> PathBuf {
    dirs::data_local_dir().unwrap_or_else(home_dir).join("com.qiuses.orchroam")
}

pub fn default_guest_dir() -> PathBuf {
    let stable = data_dir().join("workspaces");
    let old = legacy_root();
    if !stable.exists() && old.exists() { old } else { stable }
}

// Run only when launching the desktop, never from an MCP call. A single
// directory rename preserves uncommitted files, the Git index and API state.
fn relocate(old: &Path, stable: &Path) -> Result<(), String> {
    if !old.exists() || stable.exists() { return Ok(()); }
    let mut reg = read_capsules_registry(&old.join("capsules.json")).ok_or("旧目录没有完整的挂载记录")?;
    if !usable_registry(&reg, old) { return Err("旧工作区目录不完整".into()); }
    for c in &mut reg.capsules {
        let before = Path::new(&c.dir);
        check_linked_worktrees(before)?;
        c.dir = stable.join(before.file_name().ok_or("工作区路径无效")?).to_string_lossy().into_owned();
    }
    let body = serde_json::to_string_pretty(&reg).map_err(|e| e.to_string())?;
    fs::create_dir_all(stable.parent().ok_or("应用目录不可用")?).map_err(|e| e.to_string())?;
    fs::rename(old, stable).map_err(|e| e.to_string())?;
    if let Err(e) = memory_store::atomic_write(&stable.join("capsules.json"), &body) {
        fs::rename(stable, old).map_err(|_| format!("工作副本保留在 {}", stable.display()))?;
        return Err(e);
    }
    Ok(())
}

pub fn migrate_guest() {
    let old = legacy_root();
    let stable = data_dir().join("workspaces");
    if !old.exists() || stable.exists() { return; }
    if let Err(e) = relocate(&old, &stable) {
        eprintln!("旧工作区未迁移：{e}");
        return;
    }
    let previous = std::env::temp_dir().join("orch-roam-session.json");
    if let Ok(raw) = fs::read(previous) {
        if let Ok(mut meta) = serde_json::from_slice::<SessionMeta>(&raw) {
            if let Ok(rel) = Path::new(&meta.guest_dir).strip_prefix(&old) {
                meta.guest_dir = stable.join(rel).to_string_lossy().into_owned();
                if write_session_meta(&meta).is_ok() {
                    let _ = fs::remove_file(std::env::temp_dir().join("orch-roam-session.json"));
                }
            }
        }
    }
}

fn usable_registry(reg: &CapsulesRegistry, root: &Path) -> bool {
    !root.is_symlink() && reg.capsules.iter().any(|c| c.slug == reg.default_slug)
        && reg.capsules.iter().all(|c| {
            let p = Path::new(&c.dir);
            p.parent() == Some(root) && p.is_dir() && !p.is_symlink()
                && (p.join(".git").is_dir() || p.join(".orchroam-api-sync.json").is_file())
        })
}

pub fn capsules_file_path() -> PathBuf {
    default_guest_dir().join("capsules.json")
}

pub fn read_capsules_registry(path: &Path) -> Option<CapsulesRegistry> {
    let raw = fs::read_to_string(path).ok()?;
    serde_json::from_str(&raw).ok()
}

pub fn write_capsules_registry(reg: &CapsulesRegistry) -> Result<(), String> {
    let p = capsules_file_path();
    if let Some(parent) = p.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let body = serde_json::to_string_pretty(reg).map_err(|e| e.to_string())? + "\n";
    memory_store::atomic_write(&p, &body)
}

pub fn active_default_capsule_dir() -> PathBuf {
    if let Some(reg) = read_capsules_registry(&capsules_file_path()) {
        if let Some(c) = reg.capsules.iter().find(|x| x.slug == reg.default_slug).or_else(|| reg.capsules.first()) {
            return PathBuf::from(&c.dir);
        }
    }
    hosts::get_mounted_orch_dir_any()
        .or_else(|| get_mounted_orch_dir(&mcp_json_path()))
        .unwrap_or_else(default_guest_dir)
}

pub fn session_meta_path() -> PathBuf {
    if default_guest_dir() == legacy_root() {
        std::env::temp_dir().join("orch-roam-session.json")
    } else {
        data_dir().join("session.json")
    }
}

pub fn onboard_flag_path() -> PathBuf {
    home_dir().join(".orchroam-onboarded")
}

pub fn is_onboarded() -> bool {
    onboard_flag_path().is_file()
}

pub fn mark_onboarded(val: bool) -> Result<(), String> {
    let p = onboard_flag_path();
    if val {
        fs::write(&p, "1\n").map_err(|e| e.to_string())?;
    } else if p.exists() {
        let _ = fs::remove_file(&p);
    }
    Ok(())
}

pub fn read_session_meta() -> Option<SessionMeta> {
    let text = fs::read_to_string(session_meta_path()).ok()?;
    serde_json::from_str(&text).ok()
}

pub fn write_session_meta(meta: &SessionMeta) -> Result<(), String> {
    let text = serde_json::to_string_pretty(meta).map_err(|e| e.to_string())?;
    memory_store::atomic_write(&session_meta_path(), &text)
}

pub fn parse_repo_name(url: &str) -> String {
    let trimmed = url.trim().trim_end_matches('/').trim_end_matches(".git");
    let parts: Vec<&str> = trimmed.split('/').collect();
    if parts.len() >= 2 {
        format!("{}/{}", parts[parts.len() - 2], parts[parts.len() - 1])
    } else {
        trimmed.to_string()
    }
}

pub fn dir_size_bytes(path: &Path) -> u64 {
    if !path.exists() {
        return 0;
    }
    let mut total = 0u64;
    if let Ok(entries) = fs::read_dir(path) {
        for entry in entries.flatten() {
            let p = entry.path();
            if p.is_dir() {
                total = total.saturating_add(dir_size_bytes(&p));
            } else if let Ok(meta) = entry.metadata() {
                total = total.saturating_add(meta.len());
            }
        }
    }
    total
}

pub fn format_bytes(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{} B", bytes)
    } else if bytes < 1024 * 1024 {
        format!("{:.1} KB", bytes as f64 / 1024.0)
    } else {
        format!("{:.2} MB", bytes as f64 / (1024.0 * 1024.0))
    }
}

pub fn detect_workbuddy_app() -> Option<String> {
    #[cfg(target_os = "macos")]
    {
        for name in ["WorkBuddy", "WorkBuddy AI"] {
            if Path::new(&format!("/Applications/{}.app", name)).is_dir() {
                return Some(name.to_string());
            }
        }
        None
    }
    #[cfg(target_os = "windows")]
    {
        if let Ok(local) = std::env::var("LOCALAPPDATA") {
            for rel in [
                "Programs\\WorkBuddy\\WorkBuddy.exe",
                "WorkBuddy\\WorkBuddy.exe",
            ] {
                let p = Path::new(&local).join(rel);
                if p.is_file() {
                    return Some(p.to_string_lossy().to_string());
                }
            }
        }
        Some("WorkBuddy".to_string())
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        None
    }
}

pub fn find_cli(name: &str) -> Option<PathBuf> {
    if let Ok(p) = which::which(name) {
        return Some(p);
    }
    #[cfg(not(target_os = "windows"))]
    {
        for candidate in [
            home_dir().join(".local/bin").join(name),
            PathBuf::from("/opt/homebrew/bin").join(name),
            PathBuf::from("/usr/local/bin").join(name),
        ] {
            if candidate.is_file() {
                return Some(candidate);
            }
        }
    }
    None
}

pub fn get_mounted_orch_dir(mcp_path: &Path) -> Option<PathBuf> {
    let text = fs::read_to_string(mcp_path).ok()?;
    let val: Value = serde_json::from_str(&text).ok()?;
    let cfg = val.get("mcpServers")?.get(SERVER_KEY)?;
    let args = cfg.get("args")?.as_array()?;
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
    Some(default_guest_dir())
}

/// Auto-detect whether WorkBuddy has approved `my-orchestrator` in mcp-approvals.json
/// at or after `since_ms` (or at all if `since_ms == 0`).
pub fn get_dirty_memory_files(orch_dir: &Path) -> Vec<String> {
    crate::sync_guard::pending(orch_dir).unwrap_or_else(|e| vec![format!("检查失败：{e}")])
}

pub fn detect_repo_url_from_git(orch_dir: &Path) -> String {
    if !orch_dir.join(".git").is_dir() {
        return String::new();
    }
    let out = Command::new("git")
        .args(["-C", &orch_dir.to_string_lossy(), "remote", "get-url", "origin"])
        .output();
    match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout).trim().to_string(),
        _ => String::new(),
    }
}

pub fn collect_status(has_in_memory_token: bool, account_list: Vec<AccountView>) -> AppStatus {
    let mcp_path = mcp_json_path();
    let guest_dir = active_default_capsule_dir();
    let meta = read_session_meta();
    let reg = read_capsules_registry(&capsules_file_path());

    // Build expected skill names so Host Readiness Center can detect missing skills accurately
    let mut expected_skills: Vec<String> = Vec::new();
    if let Some(ref r) = reg {
        if !r.capsules.is_empty() {
            expected_skills.push(SKILL_NAME.to_string());
            expected_skills.push(SKILL_ALL_NAME.to_string());
        }
        for (_, skill, _, _) in registry_to_tuples(r) {
            if !expected_skills.contains(&skill) {
                expected_skills.push(skill);
            }
        }
    }

    let all_hosts = hosts::discover_hosts_with_skills(&expected_skills);
    let mounted_hosts: Vec<String> = all_hosts
        .iter()
        .filter(|h| h.mounted)
        .map(|h| h.id.clone())
        .collect();
    let has_capsules = reg.as_ref().is_some_and(|r| usable_registry(r, &default_guest_dir()));
    let unregistered_workspace = !has_capsules && fs::read_dir(default_guest_dir())
        .is_ok_and(|mut files| files.next().is_some());
    let mounted = has_capsules;

    let mut capsule_views = Vec::new();
    let mut all_dirty = Vec::new();
    let mut total_size = 0u64;

    if let Some(ref r) = reg {
        for c in &r.capsules {
            let p = PathBuf::from(&c.dir);
            let sz = if p.exists() { dir_size_bytes(&p) } else { 0 };
            total_size = total_size.saturating_add(sz);
            let d = if mounted && p.exists() { get_dirty_memory_files(&p) } else { vec![] };
            for f in &d {
                all_dirty.push(format!("[{}] {}", c.repo_name, f));
            }
            let alias = if !c.skill_alias.is_empty() {
                c.skill_alias.clone()
            } else {
                orchestration::sanitize_alias(&c.skill)
            };
            let orch_cfg = orchestration::load_orchestration(&p);
            let (role, template) = orchestration::detect_capsule_role(&p);
            let summary_line = orchestration::extract_capsule_summary(&p, &role);
            capsule_views.push(CapsuleView {
                slug: c.slug.clone(),
                skill_name: c.skill.clone(),
                skill_alias: alias,
                skill_command: format!("/{}", c.skill),
                repo_name: c.repo_name.clone(),
                repo_url: c.repo_url.clone(),
                dir: c.dir.clone(),
                account_id: c.account_id.clone(),
                owner_user: if !c.owner_user.is_empty() {
                    c.owner_user.clone()
                } else {
                    c.repo_name.split('/').next().unwrap_or("").to_string()
                },
                role,
                template,
                summary_line,
                preset: orch_cfg.preset,
                size_human: format_bytes(sz),
                dirty_count: d.len(),
                is_default: c.slug == r.default_slug,
                enabled_in_all: c.enabled_in_all,
            });
        }
    } else if mounted && guest_dir.exists() {
        total_size = dir_size_bytes(&guest_dir);
        all_dirty = get_dirty_memory_files(&guest_dir);
    }

    let default_cap = reg
        .as_ref()
        .and_then(|r| r.capsules.iter().find(|c| c.slug == r.default_slug).or_else(|| r.capsules.first()));

    let repo_url = default_cap
        .map(|c| c.repo_url.clone())
        .or_else(|| meta.as_ref().map(|m| m.repo_url.clone()).filter(|s| !s.is_empty()))
        .unwrap_or_else(|| detect_repo_url_from_git(&guest_dir));
    let repo_name = default_cap
        .map(|c| c.repo_name.clone())
        .or_else(|| meta.as_ref().map(|m| m.repo_name.clone()).filter(|s| !s.is_empty()))
        .unwrap_or_else(|| {
            if repo_url.is_empty() {
                "Local Orchestrator".to_string()
            } else {
                parse_repo_name(&repo_url)
            }
        });
    let started_at_ms = meta.as_ref().map(|m| m.started_at_ms).unwrap_or(0);
    let started_at_iso = meta.as_ref().map(|m| m.started_at_iso.clone()).unwrap_or_default();
    let github_user = meta.as_ref().map(|m| m.github_user.clone()).unwrap_or_default();
    // v4.0: no forced blocking login wizard; mounted == ready to enter Workbench
    let login_completed = mounted && has_in_memory_token;
    let needs_workbuddy_approval = mounted_hosts.iter().any(|h| h == "workbuddy");
    let mcp_approved = mounted && (!needs_workbuddy_approval || hosts::is_workbuddy_mcp_approved());

    // Attach accurate repo_count to each in-memory account
    let mut accounts = account_list;
    for acc in &mut accounts {
        acc.repo_count = capsule_views
            .iter()
            .filter(|c| c.account_id == acc.id || (c.account_id.is_empty() && c.owner_user.eq_ignore_ascii_case(&acc.username)))
            .count();
    }

    let size_bytes = total_size;
    let dirty_files = all_dirty;
    let wb = detect_workbuddy_app();
    let primary_host = mounted_hosts
        .first()
        .cloned()
        .unwrap_or_else(|| "workbuddy".to_string());

    AppStatus {
        onboarded: is_onboarded() || mounted,
        mounted,
        login_completed,
        github_user,
        accounts,
        hosts: all_hosts,
        mounted_hosts,
        capsules: capsule_views,
        needs_workbuddy_approval,
        repo_name,
        repo_url,
        repo_size_bytes: size_bytes,
        repo_size_human: format_bytes(size_bytes),
        started_at_ms,
        started_at_iso,
        guest_dir: guest_dir.to_string_lossy().to_string(),
        mcp_path: mcp_path.to_string_lossy().to_string(),
        skill_installed: skill_dir_path().join("SKILL.md").is_file(),
        skill_command: format!("/{}", SKILL_NAME),
        mcp_approved,
        workbuddy_detected: wb.is_some(),
        workbuddy_name: wb.unwrap_or_else(|| "WorkBuddy".to_string()),
        has_git: find_cli("git").is_some(),
        has_agy: find_cli("agy").is_some(),
        has_codex: find_cli("codex").is_some(),
        sub_harnesses: discover_sub_harnesses(&guest_dir, &primary_host),
        has_in_memory_token,
        remembered_accounts: crate::device_login::remembered(),
        unregistered_workspace,
        legacy_workspace: default_guest_dir() == legacy_root(),
        dirty_files,
        platform: std::env::consts::OS.to_string(),
    }
}

pub fn run_git_with_token(
    git_args: &[&str],
    token: &str,
    cwd: Option<&Path>,
) -> Result<Output, String> {
    let unique = format!(
        "orch-askpass-{}",
        Utc::now().timestamp_nanos_opt().unwrap_or(0)
    );
    #[cfg(target_os = "windows")]
    let askpass_path = std::env::temp_dir().join(format!("{}.cmd", unique));
    #[cfg(not(target_os = "windows"))]
    let askpass_path = std::env::temp_dir().join(format!("{}.sh", unique));

    #[cfg(target_os = "windows")]
    let script_body = "@echo off\r\necho %~1 | findstr /I \"Username\" >nul\r\nif %errorlevel%==0 (\r\n  echo x-access-token\r\n) else (\r\n  echo %ORCH_EPHEMERAL_TOKEN%\r\n)\r\n";

    #[cfg(not(target_os = "windows"))]
    let script_body = "#!/bin/sh\ncase \"$1\" in\n  *Username*|*username*) printf \"%s\\n\" \"x-access-token\" ;;\n  *) printf \"%s\\n\" \"$ORCH_EPHEMERAL_TOKEN\" ;;\nesac\n";

    fs::write(&askpass_path, script_body).map_err(|e| format!("无法创建临时凭据脚本: {}", e))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&askpass_path, fs::Permissions::from_mode(0o700));
    }

    let mut cmd = Command::new("git");
    cmd.arg("-c").arg("credential.helper=");
    if let Some(dir) = cwd {
        cmd.arg("-C").arg(dir);
    }
    cmd.args(git_args)
        .env("GIT_ASKPASS", &askpass_path)
        .env("GIT_TERMINAL_PROMPT", "0")
        .env("ORCH_EPHEMERAL_TOKEN", token);

    let output = cmd.output().map_err(|e| format!("执行 git 失败: {}", e));
    let _ = fs::remove_file(&askpass_path);
    output
}

pub fn check_repo(repo_url: &str, token: Option<&str>) -> Result<ActionResult, String> {
    let url = repo_url.trim();
    if !url.starts_with("https://") && !url.starts_with("git@") {
        return Err("仓库地址格式不正确，应以 https://github.com/... 开头".to_string());
    }
    let tok = token.unwrap_or("").trim();

    // Zero-Git fallback: use GitHub REST API directly if git is not installed
    if find_cli("git").is_none() {
        return match github_api::check_repo_via_api(url, if tok.is_empty() { None } else { Some(tok) }) {
            Ok((name, branch)) => Ok(ActionResult {
                ok: true,
                message: format!("✅ 仓库 {} 检测通过（免 Git API 直连模式，默认分支 {}）！", name, branch),
                detail: name,
            }),
            Err(e) => Err(e),
        };
    }

    let out = if !tok.is_empty() {
        run_git_with_token(&["ls-remote", "--heads", url], tok, None)?
    } else {
        Command::new("git")
            .args(["-c", "credential.helper=", "ls-remote", "--heads", url])
            .env("GIT_TERMINAL_PROMPT", "0")
            .output()
            .map_err(|e| format!("执行 git 检测失败: {}", e))?
    };

    if out.status.success() {
        let name = parse_repo_name(url);
        Ok(ActionResult {
            ok: true,
            message: format!("✅ 仓库 {} 检测通过，可正常访问！", name),
            detail: name,
        })
    } else {
        let err = String::from_utf8_lossy(&out.stderr).trim().to_string();
        if tok.is_empty() && (err.contains("could not read Username") || err.contains("Authentication failed")) {
            Ok(ActionResult {
                ok: true,
                message: "🔒 该地址为私有仓库（需要填写专属 Token 才能验证访问权限）".to_string(),
                detail: parse_repo_name(url),
            })
        } else {
            Err(format!("仓库不存在或 Token 无访问权限：\n{}", err))
        }
    }
}

fn clone_or_download_repo(url: &str, token: &str, dest_dir: &Path) -> Result<(), String> {
    fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(dest_dir, fs::Permissions::from_mode(0o700));
    }
    let repo_name = parse_repo_name(url);
    if find_cli("git").is_some() {
        let out = run_git_with_token(
            &[
                "-c",
                "core.autocrlf=false",
                "clone",
                "--depth",
                "1",
                url,
                &dest_dir.to_string_lossy(),
            ],
            token,
            None,
        )?;
        if !out.status.success() {
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(format!("拉取仓库 {} 失败：\n{}", repo_name, stderr));
        }
    } else {
        github_api::download_repo_via_api(url, token, dest_dir)
            .map_err(|e| format!("通过 API 拉取 {} 失败：{}", repo_name, e))?;
    }
    Ok(())
}

fn registry_to_tuples(reg: &CapsulesRegistry) -> Vec<(String, String, String, PathBuf)> {
    reg.capsules
        .iter()
        .filter(|c| {
            if c.slug == reg.default_slug {
                return true;
            }
            let (role, _) = orchestration::detect_capsule_role(Path::new(&c.dir));
            role == "workspace" && c.enabled_in_all
        })
        .map(|c| (c.slug.clone(), c.skill.clone(), c.repo_name.clone(), PathBuf::from(&c.dir)))
        .collect()
}

pub fn mount_capsules(
    repo_urls: &[String],
    token: &str,
    selected_hosts: &[String],
    github_user: &str,
    account_id: &str,
) -> Result<ActionResult, String> {
    let token = token.trim();
    if repo_urls.is_empty() {
        return Err("请至少选择或填写一个私有 Orchestrator 仓库".to_string());
    }
    if token.is_empty() {
        return Err("缺少 GitHub 授权 Token".to_string());
    }
    let targets: Vec<String> = if selected_hosts.is_empty() {
        vec!["workbuddy".to_string()]
    } else {
        selected_hosts.to_vec()
    };

    let root_guest = default_guest_dir();
    if root_guest.exists() {
        if fs::read_dir(&root_guest).map_err(|e| e.to_string())?.next().is_some() {
            return Err(format!("上次工作副本仍存在，请先恢复或清理：{}", root_guest.display()));
        }
    }
    fs::create_dir_all(&root_guest).map_err(|e| format!("创建临时目录失败: {}", e))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&root_guest, fs::Permissions::from_mode(0o700));
    }

    let mut records: Vec<CapsuleRecord> = Vec::new();
    let mut used_aliases: HashSet<String> = HashSet::new();
    let mut used_slugs: HashSet<String> = HashSet::new();

    for (idx, raw_url) in repo_urls.iter().enumerate() {
        let url = raw_url.trim();
        if url.is_empty() {
            continue;
        }
        let repo_name = parse_repo_name(url);
        let owner = repo_name.split('/').next().unwrap_or(github_user).to_string();
        let mut slug = orchestration::default_alias_for(&repo_name);
        if used_slugs.contains(&slug) {
            slug = format!("{}-{}", slug, idx + 1);
        }
        used_slugs.insert(slug.clone());

        let cap_dir = root_guest.join(&slug);
        if let Err(e) = clone_or_download_repo(url, token, &cap_dir) {
            let _ = fs::remove_dir_all(&root_guest);
            return Err(e);
        }

        // Read persisted alias & enabled_in_all from repo's capsule.json, else default to <owner>-<repo>
        let meta_opt = orchestration::read_capsule_meta(&cap_dir);
        let mut alias = meta_opt
            .as_ref()
            .filter(|m| !m.skill_alias.trim().is_empty())
            .map(|m| m.skill_alias.clone())
            .unwrap_or_else(|| orchestration::default_alias_for(&repo_name));
        if used_aliases.contains(&alias) {
            alias = format!("{}-{}", alias, idx + 1);
        }
        used_aliases.insert(alias.clone());
        let enabled_in_all = meta_opt.and_then(|m| m.enabled_in_all).unwrap_or(true);

        let skill = orchestration::full_skill_name(&alias);
        records.push(CapsuleRecord {
            slug,
            skill,
            skill_alias: alias,
            repo_name,
            repo_url: url.to_string(),
            dir: cap_dir.to_string_lossy().to_string(),
            account_id: account_id.to_string(),
            owner_user: if !github_user.is_empty() {
                github_user.to_string()
            } else {
                owner
            },
            enabled_in_all,
        });
    }

    if records.is_empty() {
        return Err("没有有效的仓库地址".to_string());
    }

    // GitHub lists recently updated projects first. Prefer a selected identity
    // over a project, preserving the ordering within each role.
    records.sort_by_key(|c| orchestration::detect_capsule_role(Path::new(&c.dir)).0 == "workspace");
    let default_slug = records[0].slug.clone();
    let default_dir = PathBuf::from(&records[0].dir);
    let reg = CapsulesRegistry {
        default_slug: default_slug.clone(),
        capsules: records.clone(),
    };
    write_capsules_registry(&reg)?;

    let exe_path = std::env::current_exe().map_err(|e| format!("获取当前程序路径失败: {}", e))?;
    let cap_tuples = registry_to_tuples(&reg);

    for h in &targets {
        hosts::mount_host_with_capsules(
            h,
            &exe_path,
            &default_dir,
            &capsules_file_path(),
            &default_slug,
            &cap_tuples,
        )?;
    }

    let now_local: DateTime<Local> = Local::now();
    let meta = SessionMeta {
        repo_url: records[0].repo_url.clone(),
        repo_name: records[0].repo_name.clone(),
        guest_dir: default_dir.to_string_lossy().to_string(),
        started_at_ms: Utc::now().timestamp_millis(),
        started_at_iso: now_local.format("%Y-%m-%d %H:%M:%S").to_string(),
        login_completed: true,
        mounted_hosts: targets.clone(),
        github_user: github_user.to_string(),
    };
    write_session_meta(&meta)?;
    let _ = mark_onboarded(true);

    Ok(ActionResult {
        ok: true,
        message: format!(
            "已连接 {} 个个人仓库并配置 {} 个主控（未强制重启任何软件，可在工作台按需操作）",
            records.len(),
            targets.len()
        ),
        detail: default_dir.to_string_lossy().to_string(),
    })
}

/// Append one or more repositories (from the same or a DIFFERENT GitHub account)
/// while already logged in. Detects Skill alias collisions and returns bilateral conflicts
/// if any existing capsule shares the same `orch-<alias>`.
#[allow(clippy::too_many_arguments)]
pub fn append_capsules(
    repo_urls: &[String],
    token: &str,
    github_user: &str,
    account_id: &str,
    alias_overrides: &HashMap<String, String>,
    existing_renames: &HashMap<String, String>,
    project_only: bool,
) -> Result<AppendCapsulesResult, String> {
    static APPENDING: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _guard = APPENDING.try_lock().map_err(|_| "已有仓库正在挂载，请稍后重试")?;
    if token.trim().is_empty() { return Err("缺少 GitHub 授权".into()); }
    let root = default_guest_dir();
    let result = append_in(&root, repo_urls, github_user, account_id, alias_overrides, existing_renames,
        project_only, |url, path| clone_or_download_repo(url, token.trim(), path))?;
    if !project_only || !result.ok || result.added_count == 0 { return Ok(result); }
    let reg = read_capsules_registry(&capsules_file_path()).ok_or("挂载后无法读取工作区列表，请刷新状态")?;
    let tuples = registry_to_tuples(&reg);
    let mut failed = vec![];
    for host in hosts::discover_hosts().into_iter().filter(|h| h.mounted) {
        if hosts::sync_host_skills(&host.id, &reg.default_slug, &tuples).is_err() {
            failed.push(host.id);
        }
    }
    let mut result = result;
    result.message = if failed.is_empty() {
        "项目已挂载，已刷新工作区列表和主控口令。".into()
    } else {
        format!("项目已挂载。请在工作台为 {} 补充口令。", failed.join("、"))
    };
    Ok(result)
}

#[allow(clippy::too_many_arguments)]
fn append_in(
    root_guest: &Path,
    repo_urls: &[String],
    github_user: &str,
    account_id: &str,
    alias_overrides: &HashMap<String, String>,
    existing_renames: &HashMap<String, String>,
    project_only: bool,
    clone_repo: impl Fn(&str, &Path) -> Result<(), String>,
) -> Result<AppendCapsulesResult, String> {
    if repo_urls.is_empty() {
        return Err("请至少选择一个仓库".to_string());
    }
    let registry = root_guest.join("capsules.json");
    let mut reg = read_capsules_registry(&registry)
        .ok_or("当前挂载记录无法读取，已停止追加。请刷新工作台检查原工作区。")?;
    if !reg.capsules.iter().any(|c| c.slug == reg.default_slug && Path::new(&c.dir).is_dir()) {
        return Err("当前核心身份目录不可用，已保留原工作区。".into());
    }
    let original = serde_json::to_value(&reg).map_err(|e| e.to_string())?;

    // Build effective existing aliases after applying any requested existing_renames
    let mut existing_effective: Vec<(String, String, String, String)> = Vec::new();
    for c in &reg.capsules {
        let eff_alias = existing_renames
            .get(&c.slug)
            .map(|s| orchestration::sanitize_alias(s))
            .unwrap_or_else(|| {
                if !c.skill_alias.is_empty() {
                    c.skill_alias.clone()
                } else {
                    orchestration::sanitize_alias(&c.skill)
                }
            });
        existing_effective.push((
            c.slug.clone(),
            c.repo_name.clone(),
            c.owner_user.clone(),
            eff_alias,
        ));
    }

    let staging = root_guest.join(format!("_staging_{}", Utc::now().timestamp_millis()));
    fs::create_dir(&staging).map_err(|e| e.to_string())?;
    struct Staging<'a>(&'a Path);
    impl Drop for Staging<'_> {
        fn drop(&mut self) { let _ = fs::remove_dir_all(self.0); }
    }
    let _cleanup = Staging(&staging);

    struct StagedItem {
        url: String,
        repo_name: String,
        owner: String,
        alias: String,
        overridden: bool,
        dir: PathBuf,
    }
    let mut staged: Vec<StagedItem> = Vec::new();

    for (idx, raw_url) in repo_urls.iter().enumerate() {
        let url = raw_url.trim();
        if url.is_empty() {
            continue;
        }
        let repo_name = parse_repo_name(url);
        if reg.capsules.iter().any(|c| c.repo_name.eq_ignore_ascii_case(&repo_name)) {
            continue;
        }
        let owner = repo_name.split('/').next().unwrap_or(github_user).to_string();
        let st_dir = staging.join(format!("r{}", idx));
        clone_repo(url, &st_dir)?;
        if project_only && orchestration::detect_capsule_role(&st_dir).0 != "workspace" {
            return Err(format!("{repo_name} 未识别为项目。请检查根目录的 PROJECT.md 或 capsule.json 中的 workspace 角色。原有工作区未改变。"));
        }
        let override_opt = alias_overrides
            .get(url)
            .or_else(|| alias_overrides.get(&repo_name))
            .map(|s| orchestration::sanitize_alias(s));
        let (alias, overridden) = if let Some(ov) = override_opt {
            (ov, true)
        } else {
            let from_repo = orchestration::read_capsule_meta(&st_dir)
                .filter(|m| !m.skill_alias.trim().is_empty())
                .map(|m| m.skill_alias)
                .unwrap_or_else(|| orchestration::default_alias_for(&repo_name));
            (from_repo, false)
        };
        staged.push(StagedItem {
            url: url.to_string(),
            repo_name,
            owner: if !github_user.is_empty() { github_user.to_string() } else { owner },
            alias,
            overridden,
            dir: st_dir,
        });
    }

    if staged.is_empty() {
        return Ok(AppendCapsulesResult {
            ok: true,
            message: "所选仓库均已挂载，无需重复添加。".to_string(),
            conflicts: vec![],
            added_count: 0,
        });
    }

    // Check collisions against existing_effective
    let mut conflicts: Vec<SkillConflictInfo> = Vec::new();
    for item in &staged {
        if let Some((eslug, erepo, eowner, ealias)) = existing_effective.iter().find(|x| x.3 == item.alias) {
            conflicts.push(SkillConflictInfo {
                existing_slug: eslug.clone(),
                existing_repo_name: erepo.clone(),
                existing_owner: eowner.clone(),
                existing_alias: ealias.clone(),
                incoming_repo_url: item.url.clone(),
                incoming_repo_name: item.repo_name.clone(),
                incoming_owner: item.owner.clone(),
                incoming_alias: item.alias.clone(),
            });
        }
    }

    if !conflicts.is_empty() {
        return Ok(AppendCapsulesResult {
            ok: false,
            message: format!("检测到 {} 个 Skill 名称冲突，请修改重名仓库的口令后缀。", conflicts.len()),
            conflicts,
            added_count: 0,
        });
    }

    // Cloning may take a while. A logout, switch or rename must win over a stale snapshot.
    if read_capsules_registry(&registry).and_then(|r| serde_json::to_value(r).ok()).as_ref() != Some(&original) {
        return Err("挂载期间工作区已变更，请刷新列表后重试。".into());
    }

    // Apply existing_renames first (persisted to each existing repo's capsule.json!)
    for (eslug, new_raw) in existing_renames {
        let new_alias = orchestration::sanitize_alias(new_raw);
        if let Some(c) = reg.capsules.iter_mut().find(|x| x.slug == *eslug) {
            c.skill_alias = new_alias.clone();
            c.skill = orchestration::full_skill_name(&new_alias);
            let (role, template) = orchestration::detect_capsule_role(Path::new(&c.dir));
            let _ = orchestration::write_capsule_meta(
                Path::new(&c.dir),
                &orchestration::CapsuleMeta {
                    skill_alias: new_alias,
                    display_name: c.repo_name.clone(),
                    enabled_in_all: Some(c.enabled_in_all),
                    role,
                    template,
                },
            );
        }
    }

    // Move staged capsules into final directories under root_guest
    let mut used_slugs: HashSet<String> = reg.capsules.iter().map(|c| c.slug.clone()).collect();
    let mut added = 0usize;
    for item in staged {
        let mut slug = item.alias.clone();
        let mut n = 2;
        while used_slugs.contains(&slug) {
            slug = format!("{}-{}", item.alias, n);
            n += 1;
        }
        used_slugs.insert(slug.clone());

        let final_dir = root_guest.join(&slug);
        if final_dir.exists() {
            return Err(format!("已有工作副本，请先处理：{}", final_dir.display()));
        }
        fs::rename(&item.dir, &final_dir).map_err(|e| format!("移动仓库目录失败: {}", e))?;

        // Same account as core identity defaults to enabled_in_all = true; other accounts default to false!
        let core_acc = reg
            .capsules
            .iter()
            .find(|c| c.slug == reg.default_slug)
            .or_else(|| reg.capsules.first())
            .map(|c| c.account_id.as_str())
            .unwrap_or("");
        let same_account = core_acc.is_empty() || core_acc == account_id;
        let enabled_in_all = orchestration::read_capsule_meta(&final_dir)
            .and_then(|m| m.enabled_in_all)
            .unwrap_or(same_account);

        if item.overridden {
            let (role, template) = orchestration::detect_capsule_role(&final_dir);
            let _ = orchestration::write_capsule_meta(
                &final_dir,
                &orchestration::CapsuleMeta {
                    skill_alias: item.alias.clone(),
                    display_name: item.repo_name.clone(),
                    enabled_in_all: Some(enabled_in_all),
                    role,
                    template,
                },
            );
        }

        let skill = orchestration::full_skill_name(&item.alias);
        reg.capsules.push(CapsuleRecord {
            slug: slug.clone(),
            skill,
            skill_alias: item.alias,
            repo_name: item.repo_name,
            repo_url: item.url,
            dir: final_dir.to_string_lossy().to_string(),
            account_id: account_id.to_string(),
            owner_user: item.owner,
            enabled_in_all,
        });
        if reg.default_slug.is_empty() {
            reg.default_slug = slug;
        }
        added += 1;
    }

    let body = serde_json::to_string_pretty(&reg).map_err(|e| e.to_string())? + "\n";
    memory_store::atomic_write(&registry, &body)?;

    Ok(AppendCapsulesResult {
        ok: true,
        message: format!("已成功挂载 {} 个新仓库！请在「工作台」为需要的主控软件点击「添加 Skill」。", added),
        conflicts: vec![],
        added_count: added,
    })
}

/// Rename a mounted capsule's `orch-` skill alias, persisting into its `capsule.json`
/// and immediately refreshing skills across all mounted hosts.
pub fn rename_capsule_skill(slug: &str, new_alias_raw: &str) -> Result<ActionResult, String> {
    let new_alias = orchestration::sanitize_alias(new_alias_raw);
    let mut reg = read_capsules_registry(&capsules_file_path())
        .ok_or_else(|| "当前未找到已挂载仓库".to_string())?;
    if reg.capsules.iter().any(|c| c.slug != slug && c.skill_alias == new_alias) {
        return Err(format!("口令 orch-{} 已被本机其他已挂载仓库占用，请换一个名称", new_alias));
    }
    let Some(cap) = reg.capsules.iter_mut().find(|c| c.slug == slug) else {
        return Err(format!("未找到仓库 '{}'", slug));
    };
    cap.skill_alias = new_alias.clone();
    cap.skill = orchestration::full_skill_name(&new_alias);
    let repo_name = cap.repo_name.clone();
    let cap_dir = PathBuf::from(&cap.dir);
    let (role, template) = orchestration::detect_capsule_role(&cap_dir);
    orchestration::write_capsule_meta(
        &cap_dir,
        &orchestration::CapsuleMeta {
            skill_alias: new_alias.clone(),
            display_name: repo_name.clone(),
            enabled_in_all: Some(cap.enabled_in_all),
            role,
            template,
        },
    )?;
    write_capsules_registry(&reg)?;

    let cap_tuples = registry_to_tuples(&reg);
    for h in hosts::discover_hosts().into_iter().filter(|x| x.mounted) {
        let _ = hosts::sync_host_skills(&h.id, &reg.default_slug, &cap_tuples);
    }

    Ok(ActionResult {
        ok: true,
        message: format!("已将 {} 的专属口令更新为 orch-{}（已写入仓库 capsule.json）", repo_name, new_alias),
        detail: format!("orch-{}", new_alias),
    })
}

pub fn toggle_capsule_in_all(slug: &str, enabled: bool) -> Result<ActionResult, String> {
    let mut reg = read_capsules_registry(&capsules_file_path())
        .ok_or_else(|| "当前未找到多胶囊注册表".to_string())?;
    let Some(cap) = reg.capsules.iter_mut().find(|c| c.slug == slug) else {
        return Err(format!("未找到仓库 '{}'", slug));
    };
    cap.enabled_in_all = enabled;
    let repo_name = cap.repo_name.clone();
    let cap_dir = PathBuf::from(&cap.dir);
    let (role, template) = orchestration::detect_capsule_role(&cap_dir);
    let _ = orchestration::write_capsule_meta(
        &cap_dir,
        &orchestration::CapsuleMeta {
            skill_alias: cap.skill_alias.clone(),
            display_name: repo_name.clone(),
            enabled_in_all: Some(enabled),
            role,
            template,
        },
    );
    write_capsules_registry(&reg)?;

    let cap_tuples = registry_to_tuples(&reg);
    for h in hosts::discover_hosts().into_iter().filter(|x| x.mounted) {
        let _ = hosts::sync_host_skills(&h.id, &reg.default_slug, &cap_tuples);
    }

    Ok(ActionResult {
        ok: true,
        message: format!(
            "已{}项目工作区 {}（已同步主控口令与 /orch-all 范围）",
            if enabled { "启用" } else { "收起" },
            repo_name
        ),
        detail: slug.to_string(),
    })
}

pub fn set_capsule_role(slug: &str, role: &str, template: Option<&str>) -> Result<ActionResult, String> {
    let eff_role = if role == "workspace" { "workspace" } else { "core" };
    let mut reg = read_capsules_registry(&capsules_file_path())
        .ok_or_else(|| "当前未找到多胶囊注册表".to_string())?;
    let Some(cap) = reg.capsules.iter_mut().find(|c| c.slug == slug) else {
        return Err(format!("未找到仓库 '{}'", slug));
    };
    let cap_dir = PathBuf::from(&cap.dir);
    let (_, cur_tpl) = orchestration::detect_capsule_role(&cap_dir);
    let eff_tpl = template.unwrap_or_else(|| if eff_role == "core" { "core" } else if cur_tpl == "core" { "blank" } else { &cur_tpl });
    orchestration::scaffold_capsule_files(&cap_dir, eff_role, eff_tpl, &cap.repo_name, &cap.skill_alias)?;
    let repo_name = cap.repo_name.clone();
    write_capsules_registry(&reg)?;

    let cap_tuples = registry_to_tuples(&reg);
    for h in hosts::discover_hosts().into_iter().filter(|x| x.mounted) {
        let _ = hosts::sync_host_skills(&h.id, &reg.default_slug, &cap_tuples);
    }
    Ok(ActionResult {
        ok: true,
        message: format!(
            "已将 {} 设为「{}」并补齐对应模板文件",
            repo_name,
            if eff_role == "core" { "核心身份库" } else { "项目工作区" }
        ),
        detail: eff_role.to_string(),
    })
}

pub fn switch_default_capsule(slug: &str) -> Result<ActionResult, String> {
    let mut reg = read_capsules_registry(&capsules_file_path())
        .ok_or_else(|| "当前未找到多胶囊注册表".to_string())?;
    if !reg.capsules.iter().any(|c| c.slug == slug) {
        return Err(format!("未找到胶囊 '{}'", slug));
    }
    reg.default_slug = slug.to_string();
    write_capsules_registry(&reg)?;

    let default_cap = reg.capsules.iter().find(|c| c.slug == slug).unwrap();
    let cap_tuples = registry_to_tuples(&reg);
    for h in hosts::discover_hosts().into_iter().filter(|x| x.mounted) {
        let _ = hosts::sync_host_skills(&h.id, &reg.default_slug, &cap_tuples);
    }

    if let Some(mut meta) = read_session_meta() {
        meta.repo_name = default_cap.repo_name.clone();
        meta.repo_url = default_cap.repo_url.clone();
        meta.guest_dir = default_cap.dir.clone();
        let _ = write_session_meta(&meta);
    }

    Ok(ActionResult {
        ok: true,
        message: format!("已实时切换默认仓库为 {}（免重启立即生效）", default_cap.repo_name),
        detail: default_cap.repo_name.clone(),
    })
}

pub fn enable_host(host_id: &str) -> Result<ActionResult, String> {
    let reg = read_capsules_registry(&capsules_file_path())
        .ok_or_else(|| "请先登录至少一个个人仓库".to_string())?;
    let default_cap = reg
        .capsules
        .iter()
        .find(|c| c.slug == reg.default_slug)
        .or_else(|| reg.capsules.first())
        .ok_or_else(|| "没有已挂载的仓库".to_string())?;
    let exe_path = std::env::current_exe().map_err(|e| e.to_string())?;
    let cap_tuples = registry_to_tuples(&reg);
    hosts::mount_host_with_capsules(
        host_id,
        &exe_path,
        Path::new(&default_cap.dir),
        &capsules_file_path(),
        &reg.default_slug,
        &cap_tuples,
    )?;
    Ok(ActionResult {
        ok: true,
        message: format!("已为 {} 写入 my-orchestrator MCP 与全部仓库 Skill", host_id),
        detail: host_id.to_string(),
    })
}

pub fn disable_host(host_id: &str) -> Result<ActionResult, String> {
    hosts::unmount_host(host_id);
    Ok(ActionResult {
        ok: true,
        message: format!("已从 {} 卸载 my-orchestrator 配置与 Skill", host_id),
        detail: host_id.to_string(),
    })
}

pub fn sync_skills_for_host(host_id: &str) -> Result<ActionResult, String> {
    let reg = read_capsules_registry(&capsules_file_path())
        .ok_or_else(|| "当前未找到已挂载仓库".to_string())?;
    let cap_tuples = registry_to_tuples(&reg);
    let count = hosts::sync_host_skills(host_id, &reg.default_slug, &cap_tuples)?;
    Ok(ActionResult {
        ok: true,
        message: format!("已为 {} 同步 {} 个 Skill 口令，立即可用！", host_id, count),
        detail: count.to_string(),
    })
}

pub fn push_single_capsule(orch_dir: &Path, tok: &str) -> Result<bool, String> {
    if crate::sync_guard::pending(orch_dir)?.is_empty() {
        return Ok(false);
    }
    if orch_dir.join(".git").is_dir() {
        crate::sync_guard::push(orch_dir, tok)?;
    } else {
        github_api::push_memory_via_api(orch_dir, tok)?;
    }
    ensure_synced(orch_dir)?;
    Ok(true)
}

fn ensure_synced(root: &Path) -> Result<(), String> {
    if root.join(".git").is_dir() {
        let other = crate::sync_guard::git(root, &["status", "--porcelain", "-uall", "--", ".", ":(exclude)memory/.mem.lock"])?;
        if !other.is_empty() {
            return Err(format!("仓库仍有未同步文件，已停止清理。请先备份并核对：{}", other.chars().take(400).collect::<String>()));
        }
    }
    if !crate::sync_guard::pending(root)?.is_empty() {
        return Err(format!("{} 仍有待同步变更，已停止清理", root.display()));
    }
    Ok(())
}

// Removing the primary .git directory also destroys the linked worktrees'
// object store, including commits made on a detached HEAD.
fn check_linked_worktrees(dir: &Path) -> Result<(), String> {
    let metadata = dir.join(".git/worktrees");
    match fs::read_dir(&metadata).map(|mut entries| entries.next().is_some()) {
        Ok(true) => Err(format!(
            "{} 仍有关联的 Git 工作区。请先取回改动，在委派看板清理已完成任务，再用 git worktree list 核对剩余目录。也可选择保留本机工作副本。", dir.display()
        )),
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!("无法检查关联工作区: {e}")),
        _ => Ok(()),
    }
}

fn remove_workspace(root: &Path, dir: &Path) -> Result<(), String> {
    if !dir.try_exists().map_err(|e| e.to_string())? && !dir.is_symlink() {
        return Ok(());
    }
    if dir.is_symlink() || root.is_symlink() || (dir != root && dir.parent() != Some(root))
        || !dir.canonicalize().map_err(|e| e.to_string())?.starts_with(
            root.canonicalize().map_err(|e| e.to_string())?) {
        return Err(format!("目录不在预期位置，已停止清理：{}", dir.display()));
    }
    check_linked_worktrees(dir)?;
    if dir == root {
        for entry in fs::read_dir(root).map_err(|e| e.to_string())? {
            let path = entry.map_err(|e| e.to_string())?.path();
            if path.is_dir() && !path.is_symlink() { check_linked_worktrees(&path)?; }
        }
    }
    for attempt in 0..3 {
        match fs::remove_dir_all(dir) {
            Ok(()) => break,
            Err(e) if attempt == 2 => return Err(format!("临时目录未能清理：{} ({e})", dir.display())),
            Err(_) => thread::sleep(Duration::from_millis(400)),
        }
    }
    if dir.try_exists().map_err(|e| e.to_string())? {
        return Err(format!("临时目录仍存在：{}", dir.display()));
    }
    Ok(())
}

fn sync_token<'a>(tokens: &'a HashMap<String, String>, account: &str, legacy: Option<&'a str>)
    -> Result<&'a str, String>
{
    let token = if account.is_empty() { legacy } else { tokens.get(account).map(String::as_str) };
    token.map(str::trim).filter(|s| !s.is_empty())
        .ok_or_else(|| format!("请重新授权仓库所属账号 {account}，已停止清理"))
}

pub fn unmount_single_capsule(
    slug: &str,
    push_to_cloud: bool,
    token: Option<&str>,
) -> Result<ActionResult, String> {
    let mut reg = read_capsules_registry(&capsules_file_path())
        .ok_or_else(|| "当前未找到已挂载仓库".to_string())?;
    let Some(pos) = reg.capsules.iter().position(|c| c.slug == slug) else {
        return Err(format!("未找到仓库 '{}'", slug));
    };
    let cap = reg.capsules[pos].clone();
    crate::chat_capture::before_detach(&default_guest_dir(), Some(slug))?;
    let cap_dir = PathBuf::from(&cap.dir);
    let mut pushed = false;
    if push_to_cloud && !get_dirty_memory_files(&cap_dir).is_empty() {
        let tok = token
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "缺少该仓库所属账号的 Token，无法推回云端".to_string())?;
        pushed = push_single_capsule(&cap_dir, tok)?;
    }

    reg.capsules.remove(pos);
    if push_to_cloud { ensure_synced(&cap_dir)?; }
    if !reg.capsules.iter().any(|c| c.account_id == cap.account_id) {
        crate::device_login::forget(Some(&cap.account_id))?;
    }
    remove_workspace(&default_guest_dir(), &cap_dir)?;

    if reg.capsules.is_empty() {
        return leave_guest_multi(false, false, "keep", &HashMap::new(), None);
    }

    if reg.default_slug == slug {
        reg.default_slug = reg.capsules[0].slug.clone();
    }
    write_capsules_registry(&reg)?;
    let cap_tuples = registry_to_tuples(&reg);
    for h in hosts::discover_hosts().into_iter().filter(|x| x.mounted) {
        let _ = hosts::sync_host_skills(&h.id, &reg.default_slug, &cap_tuples);
    }

    Ok(ActionResult {
        ok: true,
        message: format!(
            "已卸载仓库 {}{}",
            cap.repo_name,
            if pushed { "（变更已推回云端）" } else { "" }
        ),
        detail: cap.repo_name,
    })
}

pub fn logout_account(
    account_id: &str,
    push_to_cloud: bool,
    token: Option<&str>,
) -> Result<ActionResult, String> {
    let mut reg = read_capsules_registry(&capsules_file_path())
        .ok_or_else(|| "当前未找到已挂载仓库".to_string())?;
    let targets: Vec<CapsuleRecord> = reg
        .capsules
        .iter()
        .filter(|c| c.account_id == account_id)
        .cloned()
        .collect();

    for c in &targets {
        crate::chat_capture::before_detach(&default_guest_dir(), Some(&c.slug))?;
    }
    let mut pushed = 0usize;
    if push_to_cloud {
        for c in &targets {
            let p = PathBuf::from(&c.dir);
            if !get_dirty_memory_files(&p).is_empty() {
                let tok = token
                    .map(|s| s.trim())
                    .filter(|s| !s.is_empty())
                    .ok_or_else(|| "缺少该账号的 Token，无法推送新变更".to_string())?;
                if push_single_capsule(&p, tok)? {
                    pushed += 1;
                }
            }
        }
    }

    crate::device_login::forget(Some(account_id))?;
    for c in &targets {
        let p = PathBuf::from(&c.dir);
        if push_to_cloud && p.exists() { ensure_synced(&p)?; }
        remove_workspace(&default_guest_dir(), &p)?;
    }
    reg.capsules.retain(|c| c.account_id != account_id);

    if reg.capsules.is_empty() {
        return leave_guest_multi(false, false, "keep", &HashMap::new(), None);
    }

    if !reg.capsules.iter().any(|c| c.slug == reg.default_slug) {
        reg.default_slug = reg.capsules[0].slug.clone();
    }
    write_capsules_registry(&reg)?;
    let cap_tuples = registry_to_tuples(&reg);
    for h in hosts::discover_hosts().into_iter().filter(|x| x.mounted) {
        let _ = hosts::sync_host_skills(&h.id, &reg.default_slug, &cap_tuples);
    }

    Ok(ActionResult {
        ok: true,
        message: format!(
            "已登出该账号并卸载 {} 个仓库（推送 {} 个有变更仓库）",
            targets.len(),
            pushed
        ),
        detail: account_id.to_string(),
    })
}

pub fn mount_guest(
    repo_url: &str,
    token: &str,
    selected_hosts: &[String],
    account_id: &str,
    owner_user: &str,
) -> Result<ActionResult, String> {
    mount_capsules(&[repo_url.to_string()], token, selected_hosts, owner_user, account_id)
}

pub fn copy_text(text: &str) -> Result<(), String> {
    let mut cb = Clipboard::new().map_err(|e| format!("无法访问系统剪贴板: {}", e))?;
    cb.set_text(text.to_string())
        .map_err(|e| format!("写入剪贴板失败: {}", e))
}

pub fn quit_workbuddy_gracefully() {
    #[cfg(target_os = "macos")]
    {
        if let Some(app) = detect_workbuddy_app() {
            let _ = Command::new("osascript")
                .args(["-e", &format!("tell application \"{}\" to quit", app)])
                .output();
            thread::sleep(Duration::from_millis(1500));
        }
    }
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("taskkill")
            .args(["/IM", "WorkBuddy.exe", "/F"])
            .output();
        thread::sleep(Duration::from_millis(1200));
    }
}

pub fn open_guest_folder(orch_dir: &Path) -> Result<ActionResult, String> {
    if !orch_dir.exists() {
        return Err("本地临时目录不存在。".to_string());
    }
    #[cfg(target_os = "macos")]
    {
        let _ = Command::new("open").arg(orch_dir).spawn();
        Ok(ActionResult {
            ok: true,
            message: "已在 Finder 打开临时目录".to_string(),
            detail: orch_dir.to_string_lossy().to_string(),
        })
    }
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("explorer").arg(orch_dir).spawn();
        Ok(ActionResult {
            ok: true,
            message: "已在资源管理器打开临时目录".to_string(),
            detail: orch_dir.to_string_lossy().to_string(),
        })
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Ok(ActionResult {
            ok: true,
            message: format!("目录位置：{}", orch_dir.display()),
            detail: orch_dir.to_string_lossy().to_string(),
        })
    }
}

pub fn open_external_url(url: &str) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        Command::new("open").arg(url).spawn().map_err(|e| e.to_string())?;
    }
    #[cfg(target_os = "windows")]
    {
        Command::new("cmd").args(["/C", "start", "", url]).spawn().map_err(|e| e.to_string())?;
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Command::new("xdg-open").arg(url).spawn().map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Clean WorkBuddy local conversation transcripts matching this Orchestrator session/account.
/// mode: "keep" | "current" | "all"
fn clean_workbuddy_conversations(mode: &str, started_at_ms: i64, repo_name: &str) -> usize {
    if mode == "keep" {
        return 0;
    }
    let projects_dir = workbuddy_dir().join("projects");
    if !projects_dir.is_dir() {
        return 0;
    }

    // Gracefully close WorkBuddy first so files/DB aren't locked
    quit_workbuddy_gracefully();

    let mut removed_ids: Vec<String> = Vec::new();
    let mut removed_count = 0usize;

    if let Ok(proj_entries) = fs::read_dir(&projects_dir) {
        for proj in proj_entries.flatten() {
            let ppath = proj.path();
            if !ppath.is_dir() {
                continue;
            }
            let dir_name = ppath.file_name().and_then(|n| n.to_str()).unwrap_or("");
            let is_guest_proj = dir_name.contains("my-orch-guest");

            if let Ok(files) = fs::read_dir(&ppath) {
                for f in files.flatten() {
                    let fpath = f.path();
                    if !fpath.is_file() {
                        continue;
                    }
                    let modified_ms = f
                        .metadata()
                        .ok()
                        .and_then(|m| m.modified().ok())
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);

                    if mode == "current" && started_at_ms > 0 && modified_ms < started_at_ms - 5000 {
                        continue;
                    }

                    let matched = if is_guest_proj {
                        true
                    } else if let Ok(content) = fs::read_to_string(&fpath) {
                        let has_watermark = !repo_name.is_empty() && content.contains(repo_name);
                        let has_orch_tag = content.contains("my-orchestrator")
                            || content.contains("orch_bootstrap_context")
                            || content.contains(&format!("/{}", SKILL_NAME));
                        if !repo_name.is_empty() {
                            has_watermark && has_orch_tag
                        } else {
                            has_orch_tag
                        }
                    } else {
                        false
                    };

                    if matched {
                        if let Some(stem) = fpath.file_stem().and_then(|s| s.to_str()) {
                            removed_ids.push(stem.to_string());
                        }
                        if fs::remove_file(&fpath).is_ok() {
                            removed_count += 1;
                        }
                    }
                }
            }
            if is_guest_proj && mode == "all" {
                let _ = fs::remove_dir_all(&ppath);
            }
        }
    }

    // Also clean matching conversation stubs in space-history/conversations/
    let conv_dir = workbuddy_dir().join("space-history").join("conversations");
    if conv_dir.is_dir() && !removed_ids.is_empty() {
        for id in &removed_ids {
            let stub = conv_dir.join(format!("{}.json", id));
            if stub.is_file() {
                let _ = fs::remove_file(stub);
            }
        }
    }

    // Best-effort cleanup of matching rows in workbuddy.db if sqlite3 CLI is available
    let db_path = workbuddy_dir().join("workbuddy.db");
    if db_path.is_file() && !removed_ids.is_empty() && find_cli("sqlite3").is_some() {
        let mut sql = String::from("BEGIN TRANSACTION;\n");
        for id in &removed_ids {
            let safe_id = id.replace('\'', "");
            if !safe_id.is_empty() {
                sql.push_str(&format!("DELETE FROM sessions WHERE id = '{}';\n", safe_id));
            }
        }
        sql.push_str("COMMIT;\n");
        let _ = Command::new("sqlite3")
            .arg(&db_path)
            .arg(&sql)
            .output();
    }

    removed_count
}

pub fn leave_guest_multi(
    push_to_cloud: bool,
    keep_mcp_and_skill: bool,
    clean_chat_mode: &str,
    tokens_by_account: &HashMap<String, String>,
    fallback_token: Option<&str>,
) -> Result<ActionResult, String> {
    let meta = read_session_meta();
    let root_guest = default_guest_dir();
    let reg = read_capsules_registry(&capsules_file_path());
    crate::chat_capture::before_detach(&root_guest, None)?;
    if push_to_cloud && !reg.as_ref().is_some_and(|r| usable_registry(r, &root_guest)) {
        return Err("没有可同步的完整工作区，未推送、未清理。请检查工作目录后重新挂载。".into());
    }

    if !keep_mcp_and_skill {
        check_linked_worktrees(&root_guest)?;
        if let Some(reg) = &reg {
            for cap in &reg.capsules { check_linked_worktrees(Path::new(&cap.dir))?; }
        }
    }
    let mut pushed_count = 0usize;
    if push_to_cloud {
        let entries: Vec<(PathBuf, String)> = if let Some(ref r) = reg {
            r.capsules
                .iter()
                .map(|c| (PathBuf::from(&c.dir), c.account_id.clone()))
                .collect()
        } else {
            vec![(active_default_capsule_dir(), String::new())]
        };

        if reg.as_ref().is_none_or(|r| r.capsules.is_empty()) && root_guest.exists() && !root_guest.join(".git").is_dir()
            && !root_guest.join(".orchroam-api-sync.json").is_file() {
            return Err(format!("无法确认仓库归属，已保留目录：{}", root_guest.display()));
        }
        if let Some(r) = &reg {
            // An interrupted append may leave a directory outside the registry.
            // Never include it in recursive cleanup without an explicit discard.
            for item in fs::read_dir(&root_guest).map_err(|e| e.to_string())? {
                let path = item.map_err(|e| e.to_string())?.path();
                if path.is_dir() && !r.capsules.iter().any(|c| Path::new(&c.dir) == path) {
                    return Err(format!("发现未登记的副本，请先备份并移出该目录：{}", path.display()));
                }
            }
        }
        let mut errors = Vec::new();
        for (orch_dir, acc_id) in &entries {
            let sync = || -> Result<bool, String> {
                if !orch_dir.try_exists().map_err(|e| e.to_string())? {
                    return Ok(false);
                }
                if crate::sync_guard::pending(orch_dir)?.is_empty() {
                    return Ok(false);
                }
                let tok = sync_token(tokens_by_account, acc_id, fallback_token)?;
                push_single_capsule(orch_dir, tok)
            };
            match sync() {
                Ok(true) => pushed_count += 1,
                Ok(false) => (),
                Err(e) => errors.push(format!("{}：{e}", orch_dir.display())),
            }
        }
        if !errors.is_empty() {
            return Err(format!("已推送 {pushed_count} 个仓库，未执行清理。{}", errors.join("；")));
        }
        for (dir, _) in &entries {
            if dir.try_exists().map_err(|e| e.to_string())? {
                ensure_synced(dir)?;
            }
        }
    }
    let pushed = pushed_count > 0;
    let orch_dir = root_guest;

    let mounted_hosts: Vec<String> = hosts::discover_hosts()
        .into_iter()
        .filter(|h| h.mounted)
        .map(|h| h.id)
        .collect();
    let started_ms = meta.as_ref().map(|m| m.started_at_ms).unwrap_or(0);
    let repo_name_str = meta.as_ref().map(|m| m.repo_name.as_str()).unwrap_or("");

    let mut cleaned_chats = 0usize;
    if clean_chat_mode != "keep" && (started_ms == 0 || repo_name_str.is_empty()) {
        return Err("缺少会话归属信息，请选择保留本地对话".into());
    }
    // A deliberate logout also forgets sign-in when the user retains the workspace.
    crate::device_login::forget(None)?;
    if mounted_hosts.iter().any(|h| h == "workbuddy") {
        cleaned_chats += clean_workbuddy_conversations(clean_chat_mode, started_ms, repo_name_str);
    }
    cleaned_chats += hosts::clean_extra_host_conversations(
        &mounted_hosts,
        clean_chat_mode,
        started_ms,
        repo_name_str,
    );

    let had_claude = mounted_hosts.iter().any(|h| h == "claude");
    if !keep_mcp_and_skill {
        for h in hosts::all_host_ids() {
            hosts::unmount_host(h);
        }
        crate::extensions::unmount_all_cloud_extensions();
    }

    // Always wipe ephemeral API vault passphrase on logout!
    api_vault::wipe_ephemeral_passphrase();

    let backup_path = std::env::temp_dir().join("orch-roam-mcp-backup.json");
    if backup_path.is_file() {
        let _ = fs::remove_file(&backup_path);
    }
    if !keep_mcp_and_skill {
        if push_to_cloud {
            if let Some(reg) = &reg {
                for cap in &reg.capsules {
                    let dir = Path::new(&cap.dir);
                    if dir.try_exists().map_err(|e| e.to_string())? {
                        ensure_synced(dir)?;
                    }
                }
            }
        }
        remove_workspace(&default_guest_dir(), &orch_dir)?;
    }
    if session_meta_path().is_file() {
        fs::remove_file(session_meta_path()).map_err(|e| format!("会话元数据清理失败：{e}"))?;
    }

    let mut summary = Vec::new();
    if pushed {
        summary.push(format!("已推送并核对 {pushed_count} 个仓库"));
    } else if push_to_cloud {
        summary.push("没有待推送的仓库改动，未上传新会话".to_string());
    }
    if cleaned_chats > 0 {
        summary.push(format!("已清理 {} 条本地 Orchestrator 对话记录", cleaned_chats));
    }
    if had_claude && clean_chat_mode != "keep" {
        summary.push("Claude Desktop 对话存在云端需手动删除".to_string());
    }
    if keep_mcp_and_skill {
        summary.push("已保留本机工作副本、MCP 与 Skill".to_string());
    } else {
        summary.push("工作副本已清理".to_string());
        let remaining: Vec<_> = hosts::all_host_ids().into_iter()
            .filter(|h| hosts::is_host_mounted(h)).collect();
        if !remaining.is_empty() {
            summary.push(format!("以下宿主仍有 MCP 配置，请手动检查：{}", remaining.join("、")));
        }
    }

    Ok(ActionResult {
        ok: true,
        message: format!("登出完成：{}。", summary.join("；")),
        detail: String::new(),
    })
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DoctorCheckItem {
    pub id: String,
    pub label: String,
    pub status: String, // "ok" | "warn" | "error"
    pub detail: String,
    pub fix_action: String, // "" | "resync_skills" | "rebuild_index"
}

/// 3-second comprehensive environment health check (inspired by openviking-server doctor).
pub fn run_environment_doctor() -> Vec<DoctorCheckItem> {
    let mut items = Vec::new();
    let reg = read_capsules_registry(&capsules_file_path());
    let cap_count = reg.as_ref().map(|r| r.capsules.len()).unwrap_or(0);

    items.push(DoctorCheckItem {
        id: "capsules".to_string(),
        label: "已挂载仓库与索引".to_string(),
        status: if cap_count > 0 { "ok" } else { "warn" }.to_string(),
        detail: if cap_count > 0 {
            format!("当前已挂载 {} 个仓库胶囊", cap_count)
        } else {
            "尚未挂载任何个人仓库".to_string()
        },
        fix_action: if cap_count > 0 { "rebuild_index".to_string() } else { String::new() },
    });

    let codex = crate::harnesses::codex_binary();
    items.push(DoctorCheckItem {
        id: "codex_path".into(),
        label: "Codex CLI 路径与原生依赖".into(),
        status: if codex.is_ok() { "ok" } else { "warn" }.into(),
        detail: match codex {
            Ok(path) => format!("{} · 桌面进程 {} · 仅检查安装路径，宿主环境可能不同", path.display(), std::env::consts::ARCH),
            Err(e) => e,
        },
        fix_action: String::new(),
    });

    // Check mounted hosts + Skill YAML frontmatter validity
    let all_hosts = hosts::discover_hosts();
    let mounted_hosts: Vec<_> = all_hosts.iter().filter(|h| h.mounted).collect();
    let mut yaml_issues = Vec::new();
    for h in &mounted_hosts {
        if let Some(root) = hosts::skill_root_for(&h.id) {
            if let Ok(entries) = fs::read_dir(&root) {
                for e in entries.flatten() {
                    let md = e.path().join("SKILL.md");
                    if let Ok(txt) = fs::read_to_string(&md) {
                        if txt.contains("Personal Orchestrator") || txt.contains("OrchRoam") {
                            if txt.contains("\ndescription: [") {
                                yaml_issues.push(format!("{}/{}", h.id, e.file_name().to_string_lossy()));
                            }
                        }
                    }
                }
            }
        }
    }
    items.push(DoctorCheckItem {
        id: "skill_yaml".to_string(),
        label: "主控 Skill YAML 合法性".to_string(),
        status: if yaml_issues.is_empty() { "ok" } else { "error" }.to_string(),
        detail: if yaml_issues.is_empty() {
            format!("已检查 {} 个主控软件，所有 OrchRoam Skill Frontmatter 均合法", mounted_hosts.len())
        } else {
            format!("发现 {} 个旧版未转义 YAML Skill：{}", yaml_issues.len(), yaml_issues.join(", "))
        },
        fix_action: if yaml_issues.is_empty() { String::new() } else { "resync_skills".to_string() },
    });

    // Check WorkBuddy MCP approval if mounted
    if let Some(wb) = mounted_hosts.iter().find(|h| h.id == "workbuddy") {
        items.push(DoctorCheckItem {
            id: "wb_approval".to_string(),
            label: "WorkBuddy MCP 信任状态".to_string(),
            status: if wb.mcp_approved { "ok" } else { "warn" }.to_string(),
            detail: if wb.mcp_approved {
                "WorkBuddy 已信任 my-orchestrator MCP".to_string()
            } else {
                "需在 WorkBuddy「设置 → 安全中心 → 工具管控」中开启 my-orchestrator".to_string()
            },
            fix_action: String::new(),
        });
    }

    // Check dirty unsynced files & pending evolution proposals
    if let Some(ref r) = reg {
        let mut dirty_total = 0usize;
        let mut pending_evo = 0usize;
        for c in &r.capsules {
            let p = Path::new(&c.dir);
            dirty_total += get_dirty_memory_files(p).len();
            pending_evo += memory_store::list_evolution_proposals(p)
                .into_iter()
                .filter(|x| x.status == "pending")
                .count();
        }
        items.push(DoctorCheckItem {
            id: "dirty_sync".to_string(),
            label: "本地记忆同步状态".to_string(),
            status: if dirty_total == 0 { "ok" } else { "warn" }.to_string(),
            detail: if dirty_total == 0 {
                "所有已挂载仓库均干净，无未推送变更".to_string()
            } else {
                format!("有 {} 个文件待同步至 GitHub（退出或单库卸载时自动推送）", dirty_total)
            },
            fix_action: String::new(),
        });
        items.push(DoctorCheckItem {
            id: "evolution_queue".to_string(),
            label: "自进化待审队列".to_string(),
            status: if pending_evo == 0 { "ok" } else { "warn" }.to_string(),
            detail: if pending_evo == 0 {
                "暂无待确认的进化建议".to_string()
            } else {
                format!("有 {} 条自进化建议待你在「记忆中心 → 进化建议」审阅采纳", pending_evo)
            },
            fix_action: String::new(),
        });
    }

    items
}

pub fn fix_doctor_issue(action: &str) -> Result<String, String> {
    let reg = read_capsules_registry(&capsules_file_path())
        .ok_or_else(|| "当前未挂载任何仓库".to_string())?;
    match action {
        "resync_skills" => {
            let tuples = registry_to_tuples(&reg);
            let mut total = 0usize;
            for h in hosts::discover_hosts().into_iter().filter(|x| x.mounted) {
                total += hosts::sync_host_skills(&h.id, &reg.default_slug, &tuples)?;
            }
            Ok(format!("已重新生成并修复 {} 个主控 Skill（YAML 100% 合法）", total))
        }
        "rebuild_index" => {
            for c in &reg.capsules {
                let _ = memory_store::build_memory_tree(Path::new(&c.dir), &c.slug, &c.repo_name);
            }
            Ok(format!("已为 {} 个仓库重建 .orch-index.json（L0 摘要索引）", reg.capsules.len()))
        }
        _ => Ok("无需自动修复".to_string()),
    }
}

#[cfg(test)]
mod logout_tests {
    use super::*;

    #[test]
    fn migrate_workspace_survives_temp_cleanup_without_overwrite() {
        let top = std::env::temp_dir().join(crate::jobs::gen_id("move"));
        let old = top.join("temp");
        let new = top.join("app/workspaces");
        let core = old.join("core");
        fs::create_dir_all(core.join(".git")).unwrap();
        fs::write(core.join("pending.md"),"edit").unwrap();
        let meta=serde_json::json!({"default_slug":"core","capsules":[{
            "slug":"core","skill":"orch-test","dir":core,"repo_name":"demo/sample","repo_url":"fixture"
        }]});
        fs::write(old.join("capsules.json"),meta.to_string()).unwrap();
        relocate(&old, &new).unwrap();
        let reg = read_capsules_registry(&new.join("capsules.json")).unwrap();
        assert!(!usable_registry(&reg,&old));
        assert!(usable_registry(&reg,&new));
        assert_eq!(fs::read_to_string(new.join("core/pending.md")).unwrap(),"edit");
        fs::create_dir_all(&old).unwrap();
        fs::write(old.join("extra"),"untouched").unwrap();
        relocate(&old, &new).unwrap();
        assert!(old.join("extra").exists());
        fs::remove_dir_all(top).unwrap();
    }

    #[test]
    fn append_project_keeps_core_and_picks_up_existing_alias() {
        let root = std::env::temp_dir().join(crate::jobs::gen_id("attach-test"));
        let core = root.join("identity");
        fs::create_dir_all(&core).unwrap();
        let registry = root.join("capsules.json");
        let original = serde_json::json!({
            "default_slug":"identity",
            "capsules":[{"slug":"identity","skill":"orch-identity","skill_alias":"identity",
                "repo_name":"alice/Orchestrator","repo_url":"fixture", "dir":core,
                "account_id":"oauth:alice","owner_user":"alice","enabled_in_all":true}]
        });
        fs::write(&registry,original.to_string()).unwrap();
        let urls = vec!["https://github.com/alice/Notebook.git".to_string()];
        let append = |alias: &str, role: &str| append_in(
            &root, &urls, "alice", "oauth:alice", &HashMap::new(), &HashMap::new(), true,
            |_, dest| {
                fs::create_dir_all(dest).unwrap();
                fs::write(dest.join("capsule.json"), serde_json::json!({
                    "skill_alias":alias, "role":role, "enabled_in_all":true
                }).to_string()).unwrap();
                Ok(())
            });
        assert!(append("alt", "core").is_err());
        assert!(!append("identity", "workspace").unwrap().ok);
        assert_eq!(fs::read_dir(&root).unwrap().count(), 2);
        assert_eq!(append("notes","workspace").unwrap().added_count, 1);
        assert_eq!(append("notes","workspace").unwrap().added_count, 0);
        let reg = read_capsules_registry(&registry).unwrap();
        assert_eq!(reg.default_slug, "identity");
        assert_eq!(reg.capsules.len(), 2);
        assert_eq!(serde_json::to_value(&reg.capsules[0]).unwrap(), original["capsules"][0]);
        assert_eq!(reg.capsules[1].account_id, "oauth:alice");
        assert_eq!(reg.capsules[1].owner_user, "alice");
        assert_eq!(registry_to_tuples(&reg)[1].1, "orch-notes");
        assert!(root.join("notes/capsule.json").is_file());
        let linked = |before_commit: bool| append_in(
            &root, &["https://github.com/bob/Demo.git".into()], "bob", "oauth:bob",
            &HashMap::new(), &HashMap::new(), true,
            |_, dest| {
                fs::create_dir_all(dest).unwrap();
                fs::write(dest.join("capsule.json"), r#"{"role":"workspace"}"#).unwrap();
                if before_commit {
                    let mut changed = reg.clone();
                    changed.capsules[1].enabled_in_all = false;
                    fs::write(&registry, serde_json::to_string(&changed).unwrap()).unwrap();
                }
                Ok(())
            });
        assert!(linked(true).unwrap_err().contains("工作区已变更"));
        assert!(!root.join("bob-demo").exists());
        assert_eq!(linked(false).unwrap().added_count, 1);
        let after = read_capsules_registry(&registry).unwrap();
        assert_eq!(after.capsules[2].skill, "orch-bob-demo");
        assert!(!after.capsules[2].enabled_in_all);
        assert_eq!(registry_to_tuples(&after).len(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn missing_account_never_uses_another_token() {
        let tokens = HashMap::from([("b".into(), "token-b".into())]);
        assert!(sync_token(&tokens, "a", Some("fallback")).is_err());
        assert_eq!(sync_token(&tokens, "b", None).unwrap(), "token-b");
        assert_eq!(sync_token(&tokens, "", Some("legacy")).unwrap(), "legacy");
    }

    #[test]
    fn cleanup_refuses_unrelated_directory() {
        let dir = std::env::temp_dir().join(format!("orch-cleanup-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let guest = dir.join("guest");
        let other = dir.join("other");
        fs::create_dir(&guest).unwrap();
        fs::create_dir(&other).unwrap();
        assert!(remove_workspace(&guest, &other).is_err());
        assert!(other.exists());
        let linked = guest.join("capsule/.git/worktrees/job");
        fs::create_dir_all(&linked).unwrap();
        assert!(remove_workspace(&guest, &guest).is_err());
        assert!(linked.exists());
        fs::remove_dir(&linked).unwrap();
        remove_workspace(&guest, &guest).unwrap();
        assert!(!guest.exists());
        fs::remove_dir_all(dir).unwrap();
    }
}
