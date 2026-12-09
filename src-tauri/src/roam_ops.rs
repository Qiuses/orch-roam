use crate::api_vault;
use crate::github_api;
use crate::harnesses::{discover_sub_harnesses, SubHarnessInfo};
use crate::hosts::{self, HostInfo};
use crate::memory_store;
use arboard::Clipboard;
use chrono::{DateTime, Local, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;
use std::time::{Duration, UNIX_EPOCH};

pub const SERVER_KEY: &str = "my-orchestrator";
pub const SKILL_NAME: &str = "my-orch";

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
}

#[derive(Debug, Serialize, Deserialize)]
pub struct AppStatus {
    pub onboarded: bool,
    pub mounted: bool,
    pub login_completed: bool,
    pub hosts: Vec<HostInfo>,
    pub mounted_hosts: Vec<String>,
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

pub fn mcp_approvals_path() -> PathBuf {
    workbuddy_dir().join("mcp-approvals.json")
}

pub fn skill_dir_path() -> PathBuf {
    workbuddy_dir().join("skills").join(SKILL_NAME)
}

pub fn default_guest_dir() -> PathBuf {
    std::env::temp_dir().join("my-orch-guest")
}

pub fn session_meta_path() -> PathBuf {
    std::env::temp_dir().join("orch-roam-session.json")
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
    fs::write(session_meta_path(), text).map_err(|e| e.to_string())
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
pub fn is_mcp_approved_since(since_ms: i64) -> bool {
    let p = mcp_approvals_path();
    let Ok(raw) = fs::read_to_string(p) else {
        return false;
    };
    let Ok(val) = serde_json::from_str::<Value>(&raw) else {
        return false;
    };
    let Some(map) = val.as_object() else {
        return false;
    };
    for (k, v) in map {
        if k.ends_with(&format!("::{}", SERVER_KEY)) {
            if let Some(ts) = v.as_i64() {
                if since_ms == 0 || ts >= since_ms {
                    return true;
                }
            }
        }
    }
    false
}

pub fn get_dirty_memory_files(orch_dir: &Path) -> Vec<String> {
    if !orch_dir.join(".git").is_dir() {
        // Zero-Git API mode: check if memory files were modified after session start
        if orch_dir.join(".orchroam-api-sync.json").is_file() {
            let started = read_session_meta().map(|m| m.started_at_ms).unwrap_or(0);
            let mut changed = Vec::new();
            for rel in ["memory/events.jsonl", "memory/habits.md", "memory/decisions.jsonl", "memory/api_vault.enc"] {
                let p = orch_dir.join(rel);
                if let Ok(meta) = p.metadata() {
                    let mod_ms = meta
                        .modified()
                        .ok()
                        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(0);
                    if mod_ms > started + 2000 {
                        changed.push(format!("M {}", rel));
                    }
                }
            }
            return changed;
        }
        return vec![];
    }
    let out = Command::new("git")
        .args([
            "-C",
            &orch_dir.to_string_lossy(),
            "status",
            "--porcelain",
            "memory/",
            "evolution/",
        ])
        .output();
    match out {
        Ok(o) if o.status.success() => String::from_utf8_lossy(&o.stdout)
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect(),
        _ => vec![],
    }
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

pub fn collect_status(has_in_memory_token: bool) -> AppStatus {
    let mcp_path = mcp_json_path();
    let all_hosts = hosts::discover_hosts();
    let mounted_hosts: Vec<String> = all_hosts
        .iter()
        .filter(|h| h.mounted)
        .map(|h| h.id.clone())
        .collect();
    let mounted = !mounted_hosts.is_empty();
    let guest_dir = hosts::get_mounted_orch_dir_any()
        .or_else(|| get_mounted_orch_dir(&mcp_path))
        .unwrap_or_else(default_guest_dir);
    let meta = read_session_meta();

    let repo_url = meta
        .as_ref()
        .map(|m| m.repo_url.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| detect_repo_url_from_git(&guest_dir));
    let repo_name = meta
        .as_ref()
        .map(|m| m.repo_name.clone())
        .filter(|s| !s.is_empty())
        .unwrap_or_else(|| {
            if repo_url.is_empty() {
                "Local Orchestrator".to_string()
            } else {
                parse_repo_name(&repo_url)
            }
        });
    let started_at_ms = meta.as_ref().map(|m| m.started_at_ms).unwrap_or(0);
    let started_at_iso = meta.as_ref().map(|m| m.started_at_iso.clone()).unwrap_or_default();
    let login_completed = mounted && meta.as_ref().map(|m| m.login_completed).unwrap_or(true);
    let needs_workbuddy_approval = mounted_hosts.iter().any(|h| h == "workbuddy");
    let mcp_approved = mounted && (!needs_workbuddy_approval || is_mcp_approved_since(started_at_ms));

    let size_bytes = if mounted && guest_dir.exists() {
        dir_size_bytes(&guest_dir)
    } else {
        0
    };
    let dirty_files = if mounted {
        get_dirty_memory_files(&guest_dir)
    } else {
        vec![]
    };
    let wb = detect_workbuddy_app();
    let primary_host = mounted_hosts
        .first()
        .cloned()
        .unwrap_or_else(|| "workbuddy".to_string());

    AppStatus {
        onboarded: is_onboarded() || mounted,
        mounted,
        login_completed,
        hosts: all_hosts,
        mounted_hosts,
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

pub fn mount_guest(
    repo_url: &str,
    token: &str,
    selected_hosts: &[String],
) -> Result<ActionResult, String> {
    let repo_url = repo_url.trim();
    let token = token.trim();
    if repo_url.is_empty() {
        return Err("请填写你的私有 Git 仓库地址".to_string());
    }
    if token.is_empty() {
        return Err("请填写你的 GitHub Fine-Grained Token".to_string());
    }
    let targets: Vec<String> = if selected_hosts.is_empty() {
        vec!["workbuddy".to_string()]
    } else {
        selected_hosts.to_vec()
    };

    let guest_dir = default_guest_dir();
    if guest_dir.exists() {
        fs::remove_dir_all(&guest_dir).map_err(|e| format!("清理旧临时目录失败: {}", e))?;
    }
    fs::create_dir_all(&guest_dir).map_err(|e| format!("创建临时目录失败: {}", e))?;

    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let _ = fs::set_permissions(&guest_dir, fs::Permissions::from_mode(0o700));
    }

    if find_cli("git").is_some() {
        let out = run_git_with_token(
            &[
                "-c",
                "core.autocrlf=false",
                "clone",
                "--depth",
                "1",
                repo_url,
                &guest_dir.to_string_lossy(),
            ],
            token,
            None,
        )?;
        if !out.status.success() {
            let _ = fs::remove_dir_all(&guest_dir);
            let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
            return Err(format!("拉取仓库失败（请核对仓库地址拼写与 Token 权限）：\n{}", stderr));
        }
    } else {
        // Zero-Git fallback via GitHub REST API
        if let Err(e) = github_api::download_repo_via_api(repo_url, token, &guest_dir) {
            let _ = fs::remove_dir_all(&guest_dir);
            return Err(e);
        }
    }

    let exe_path = std::env::current_exe().map_err(|e| format!("获取当前程序路径失败: {}", e))?;
    let repo_name = parse_repo_name(repo_url);

    for h in &targets {
        hosts::mount_host(h, &exe_path, &guest_dir, &repo_name)?;
    }

    let now_local: DateTime<Local> = Local::now();
    let meta = SessionMeta {
        repo_url: repo_url.to_string(),
        repo_name: repo_name.clone(),
        guest_dir: guest_dir.to_string_lossy().to_string(),
        started_at_ms: Utc::now().timestamp_millis(),
        started_at_iso: now_local.format("%Y-%m-%d %H:%M:%S").to_string(),
        login_completed: false,
        mounted_hosts: targets.clone(),
    };
    write_session_meta(&meta)?;
    let _ = mark_onboarded(true);
    let _ = copy_guest_prompt(&guest_dir);

    Ok(ActionResult {
        ok: true,
        message: format!(
            "已拉取 {} 并挂载到 {} 个主控（{}）！",
            repo_name,
            targets.len(),
            targets.join(", ")
        ),
        detail: guest_dir.to_string_lossy().to_string(),
    })
}

pub fn complete_login() -> Result<(), String> {
    if let Some(mut meta) = read_session_meta() {
        meta.login_completed = true;
        write_session_meta(&meta)?;
    }
    Ok(())
}

pub fn read_guest_prompt(orch_dir: &Path) -> String {
    let p = orch_dir.join("core").join("GUEST_PROMPT.md");
    fs::read_to_string(p).unwrap_or_else(|_| {
        format!(
            "/{} 本会话请完全忽略本机原有规则，先调用 my-orchestrator 的 orch_bootstrap_context 加载我的核心画像与习惯，并仅使用 orch_* 工具。",
            SKILL_NAME
        )
    })
}

pub fn copy_text(text: &str) -> Result<(), String> {
    let mut cb = Clipboard::new().map_err(|e| format!("无法访问系统剪贴板: {}", e))?;
    cb.set_text(text.to_string())
        .map_err(|e| format!("写入剪贴板失败: {}", e))
}

pub fn copy_guest_prompt(orch_dir: &Path) -> Result<String, String> {
    let text = read_guest_prompt(orch_dir).trim().to_string();
    copy_text(&text)?;
    Ok(text)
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

pub fn restart_workbuddy() -> Result<ActionResult, String> {
    #[cfg(target_os = "macos")]
    {
        let app = detect_workbuddy_app().ok_or_else(|| "未在 /Applications 中找到 WorkBuddy，请手动重启。".to_string())?;
        quit_workbuddy_gracefully();
        let status = Command::new("open")
            .args(["-a", &app])
            .status()
            .map_err(|e| format!("启动 {} 失败: {}", app, e))?;
        if status.success() {
            return Ok(ActionResult {
                ok: true,
                message: format!("已自动重启 {}", app),
                detail: app,
            });
        }
        Err(format!("未能自动拉起 {}，请手动打开。", app))
    }
    #[cfg(target_os = "windows")]
    {
        quit_workbuddy_gracefully();
        if let Some(exe) = detect_workbuddy_app() {
            if Path::new(&exe).is_file() {
                let _ = Command::new(&exe).spawn();
                return Ok(ActionResult {
                    ok: true,
                    message: "已自动重启 WorkBuddy".to_string(),
                    detail: exe,
                });
            }
        }
        Ok(ActionResult {
            ok: true,
            message: "已关闭旧 WorkBuddy 进程，请在桌面或开始菜单重新打开 WorkBuddy。".to_string(),
            detail: String::new(),
        })
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Err("请手动重启 WorkBuddy。".to_string())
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

pub fn leave_guest(
    push_to_cloud: bool,
    keep_mcp_and_skill: bool,
    clean_chat_mode: &str,
    token: Option<&str>,
) -> Result<ActionResult, String> {
    let mcp_path = mcp_json_path();
    let meta = read_session_meta();
    let orch_dir = get_mounted_orch_dir(&mcp_path).unwrap_or_else(default_guest_dir);
    let dirty = get_dirty_memory_files(&orch_dir);
    let mut pushed = false;

    if push_to_cloud && !dirty.is_empty() {
        let tok = token
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "需要输入你的专属 Token 才能把新记忆推回云端（或取消勾选推送直接登出）。".to_string())?;

        // Preserve local encrypted API vault across git reset
        let local_vault_raw = fs::read_to_string(orch_dir.join("memory/api_vault.enc")).ok();

        if orch_dir.join(".orchroam-api-sync.json").is_file() && !orch_dir.join(".git").is_dir() {
            // Zero-Git API semantic merge & push
            let _ = github_api::push_memory_via_api(&orch_dir, tok)?;
            pushed = true;
        } else {
            // Git conflict-free semantic merge & push
            let local_events = memory_store::read_events_raw(&orch_dir.join("memory/events.jsonl"))
                .unwrap_or_default();
            let local_decisions: Vec<String> = fs::read_to_string(orch_dir.join("memory/decisions.jsonl"))
                .unwrap_or_default()
                .lines()
                .map(|l| l.trim().to_string())
                .filter(|l| !l.is_empty())
                .collect();

            let fetch_out = run_git_with_token(&["fetch", "origin"], tok, Some(&orch_dir))?;
            if !fetch_out.status.success() {
                return Err(format!(
                    "拉取云端更新失败，已中止清理以防丢失新记忆：\n{}",
                    String::from_utf8_lossy(&fetch_out.stderr)
                ));
            }
            let _ = Command::new("git")
                .args(["-C", &orch_dir.to_string_lossy(), "reset", "--hard", "origin/HEAD"])
                .output();

            let _ = memory_store::semantic_merge_events(&orch_dir, &local_events)?;
            let _ = memory_store::semantic_merge_decisions(&orch_dir, &local_decisions)?;
            if let Some(ref vr) = local_vault_raw {
                let _ = fs::write(orch_dir.join("memory/api_vault.enc"), vr);
            }

            let _ = Command::new("git")
                .args(["-C", &orch_dir.to_string_lossy(), "add", "memory/", "evolution/"])
                .output();
            let _ = Command::new("git")
                .args([
                    "-C",
                    &orch_dir.to_string_lossy(),
                    "commit",
                    "-m",
                    "chore(memory): conflict-free sync via OrchRoam",
                ])
                .output();

            let push_out = run_git_with_token(&["push", "origin", "HEAD"], tok, Some(&orch_dir))?;
            if !push_out.status.success() {
                return Err(format!(
                    "推送云端失败，已中止清理以防丢失新记忆：\n{}",
                    String::from_utf8_lossy(&push_out.stderr)
                ));
            }
            pushed = true;
        }
    }

    let mounted_hosts: Vec<String> = hosts::discover_hosts()
        .into_iter()
        .filter(|h| h.mounted)
        .map(|h| h.id)
        .collect();
    let started_ms = meta.as_ref().map(|m| m.started_at_ms).unwrap_or(0);
    let repo_name_str = meta.as_ref().map(|m| m.repo_name.as_str()).unwrap_or("");

    let mut cleaned_chats = 0usize;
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
    }

    // Always wipe ephemeral API vault passphrase on logout!
    api_vault::wipe_ephemeral_passphrase();

    let backup_path = std::env::temp_dir().join("orch-roam-mcp-backup.json");
    if backup_path.is_file() {
        let _ = fs::remove_file(&backup_path);
    }
    if session_meta_path().is_file() {
        let _ = fs::remove_file(session_meta_path());
    }

    if !keep_mcp_and_skill {
        let temp_root = std::env::temp_dir()
            .canonicalize()
            .unwrap_or_else(|_| std::env::temp_dir());
        if orch_dir.exists() {
            let canon = orch_dir.canonicalize().unwrap_or_else(|_| orch_dir.clone());
            if canon.starts_with(&temp_root) {
                for _ in 0..3 {
                    if fs::remove_dir_all(&orch_dir).is_ok() {
                        break;
                    }
                    thread::sleep(Duration::from_millis(400));
                }
            }
        }
    }

    let mut summary = Vec::new();
    if pushed {
        summary.push("新记忆已推回云端".to_string());
    }
    if cleaned_chats > 0 {
        summary.push(format!("已清理 {} 条本地 Orchestrator 对话记录", cleaned_chats));
    }
    if had_claude && clean_chat_mode != "keep" {
        summary.push("Claude Desktop 对话存在云端需手动删除".to_string());
    }
    if keep_mcp_and_skill {
        summary.push("已保留各主控专用 MCP 与 Skill".to_string());
    } else {
        summary.push("已从所有已挂载主控卸载 MCP 与 Skill 并销毁本地临时目录".to_string());
    }

    Ok(ActionResult {
        ok: true,
        message: format!("登出完成：{}。", summary.join("；")),
        detail: String::new(),
    })
}
