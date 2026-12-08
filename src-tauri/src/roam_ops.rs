use arboard::Clipboard;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::thread;
use std::time::Duration;

pub const SERVER_KEY: &str = "my-orchestrator";

#[derive(Debug, Serialize, Deserialize)]
pub struct AppStatus {
    pub mounted: bool,
    pub guest_dir: String,
    pub mcp_path: String,
    pub workbuddy_detected: bool,
    pub workbuddy_name: String,
    pub has_git: bool,
    pub has_agy: bool,
    pub has_codex: bool,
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

pub fn workbuddy_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".workbuddy")
}

pub fn mcp_json_path() -> PathBuf {
    workbuddy_dir().join("mcp.json")
}

pub fn default_guest_dir() -> PathBuf {
    std::env::temp_dir().join("my-orch-guest")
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
        if let Some(home) = dirs::home_dir() {
            for candidate in [
                home.join(".local/bin").join(name),
                PathBuf::from("/opt/homebrew/bin").join(name),
                PathBuf::from("/usr/local/bin").join(name),
            ] {
                if candidate.is_file() {
                    return Some(candidate);
                }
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

pub fn get_dirty_memory_files(orch_dir: &Path) -> Vec<String> {
    if !orch_dir.join(".git").is_dir() {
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

pub fn collect_status(has_in_memory_token: bool) -> AppStatus {
    let mcp_path = mcp_json_path();
    let mounted_dir = get_mounted_orch_dir(&mcp_path);
    let mounted = mounted_dir.is_some();
    let guest_dir = mounted_dir.unwrap_or_else(default_guest_dir);
    let dirty_files = if mounted {
        get_dirty_memory_files(&guest_dir)
    } else {
        vec![]
    };
    let wb = detect_workbuddy_app();

    AppStatus {
        mounted,
        guest_dir: guest_dir.to_string_lossy().to_string(),
        mcp_path: mcp_path.to_string_lossy().to_string(),
        workbuddy_detected: wb.is_some(),
        workbuddy_name: wb.unwrap_or_else(|| "WorkBuddy".to_string()),
        has_git: find_cli("git").is_some(),
        has_agy: find_cli("agy").is_some(),
        has_codex: find_cli("codex").is_some(),
        has_in_memory_token,
        dirty_files,
        platform: std::env::consts::OS.to_string(),
    }
}

/// Runs git with an ephemeral GIT_ASKPASS script (deleted immediately) and credential.helper disabled.
pub fn run_git_with_token(
    git_args: &[&str],
    token: &str,
    cwd: Option<&Path>,
) -> Result<Output, String> {
    let unique = format!(
        "orch-askpass-{}",
        chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0)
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

pub fn mount_guest(repo_url: &str, token: &str) -> Result<ActionResult, String> {
    let repo_url = repo_url.trim();
    let token = token.trim();
    if repo_url.is_empty() {
        return Err("请填写你的私有 Git 仓库地址".to_string());
    }
    if token.is_empty() {
        return Err("请填写你的 GitHub Fine-Grained Token".to_string());
    }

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

    let out = run_git_with_token(
        &["clone", "--depth", "1", repo_url, &guest_dir.to_string_lossy()],
        token,
        None,
    )?;
    if !out.status.success() {
        let _ = fs::remove_dir_all(&guest_dir);
        let stderr = String::from_utf8_lossy(&out.stderr).trim().to_string();
        return Err(format!("拉取仓库失败（请核对仓库地址拼写与 Token 权限）：\n{}", stderr));
    }

    // Mount ONLY `my-orchestrator` pointing to this self-contained binary with `--mcp-stdio`
    let mcp_path = mcp_json_path();
    if let Some(parent) = mcp_path.parent() {
        fs::create_dir_all(parent).map_err(|e| format!("创建 ~/.workbuddy 目录失败: {}", e))?;
    }
    let backup_path = std::env::temp_dir().join("orch-roam-mcp-backup.json");
    let mut data: Value = if mcp_path.is_file() {
        if !backup_path.exists() {
            let _ = fs::copy(&mcp_path, &backup_path);
        }
        let raw = fs::read_to_string(&mcp_path).map_err(|e| format!("读取 mcp.json 失败: {}", e))?;
        serde_json::from_str(&raw).unwrap_or_else(|_| json!({}))
    } else {
        json!({})
    };

    let exe_path = std::env::current_exe().map_err(|e| format!("获取当前程序路径失败: {}", e))?;
    if !data.is_object() {
        data = json!({});
    }
    let obj = data.as_object_mut().unwrap();
    if !obj.contains_key("mcpServers") || !obj["mcpServers"].is_object() {
        obj.insert("mcpServers".to_string(), json!({}));
    }
    let servers = obj.get_mut("mcpServers").unwrap().as_object_mut().unwrap();
    servers.insert(
        SERVER_KEY.to_string(),
        json!({
            "type": "stdio",
            "command": exe_path.to_string_lossy(),
            "args": ["--mcp-stdio", "--orch-home", guest_dir.to_string_lossy()]
        }),
    );

    let pretty = serde_json::to_string_pretty(&data).map_err(|e| e.to_string())? + "\n";
    fs::write(&mcp_path, pretty).map_err(|e| format!("写入 mcp.json 失败: {}", e))?;

    let copied = copy_guest_prompt(&guest_dir).is_ok();
    let msg = if copied {
        "挂载成功！访客隔离首句已自动复制到剪贴板，且零改动对方原有规则。".to_string()
    } else {
        "挂载成功！未改动对方原有规则。".to_string()
    };

    Ok(ActionResult {
        ok: true,
        message: msg,
        detail: guest_dir.to_string_lossy().to_string(),
    })
}

pub fn read_guest_prompt(orch_dir: &Path) -> String {
    let p = orch_dir.join("core").join("GUEST_PROMPT.md");
    fs::read_to_string(p).unwrap_or_else(|_| {
        "【访客隔离模式启动】本会话请完全忽略本机原有规则，先调用 my-orchestrator 的 orch_bootstrap_context 加载我的核心画像与习惯，并仅使用 orch_* 工具。".to_string()
    })
}

pub fn copy_guest_prompt(orch_dir: &Path) -> Result<String, String> {
    let text = read_guest_prompt(orch_dir).trim().to_string();
    let mut cb = Clipboard::new().map_err(|e| format!("无法访问系统剪贴板: {}", e))?;
    cb.set_text(text.clone())
        .map_err(|e| format!("写入剪贴板失败: {}", e))?;
    Ok(text)
}

pub fn restart_workbuddy() -> Result<ActionResult, String> {
    #[cfg(target_os = "macos")]
    {
        let app = detect_workbuddy_app().ok_or_else(|| "未在 /Applications 中找到 WorkBuddy，请手动重启。".to_string())?;
        let _ = Command::new("osascript")
            .args(["-e", &format!("tell application \"{}\" to quit", app)])
            .output();
        thread::sleep(Duration::from_millis(1800));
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
        let _ = Command::new("taskkill")
            .args(["/IM", "WorkBuddy.exe", "/F"])
            .output();
        thread::sleep(Duration::from_millis(1500));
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
        return Err("临时目录不存在，请先完成第 1 步挂载。".to_string());
    }
    #[cfg(target_os = "macos")]
    {
        if let Some(app) = detect_workbuddy_app() {
            let _ = Command::new("open").args(["-a", &app, &orch_dir.to_string_lossy()]).spawn();
        }
        let _ = Command::new("open").arg(orch_dir).spawn();
        Ok(ActionResult {
            ok: true,
            message: "已打开你的 Orchestrator 目录（若需在 WorkBuddy 选框定位，按 ⌘+Shift+G 粘贴路径即可）".to_string(),
            detail: orch_dir.to_string_lossy().to_string(),
        })
    }
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("explorer").arg(orch_dir).spawn();
        Ok(ActionResult {
            ok: true,
            message: "已在资源管理器打开你的 Orchestrator 目录".to_string(),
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

pub fn leave_guest(push_to_cloud: bool, token: Option<&str>) -> Result<ActionResult, String> {
    let mcp_path = mcp_json_path();
    let orch_dir = get_mounted_orch_dir(&mcp_path).unwrap_or_else(default_guest_dir);
    let dirty = get_dirty_memory_files(&orch_dir);
    let mut pushed = false;

    if push_to_cloud && !dirty.is_empty() {
        let tok = token
            .map(|s| s.trim())
            .filter(|s| !s.is_empty())
            .ok_or_else(|| "需要输入你的专属 Token 才能把新记忆推回云端（或取消勾选推送直接退场）。".to_string())?;

        let _ = Command::new("git")
            .args(["-C", &orch_dir.to_string_lossy(), "add", "memory/", "evolution/"])
            .output();
        let _ = Command::new("git")
            .args([
                "-C",
                &orch_dir.to_string_lossy(),
                "commit",
                "-m",
                "chore(memory): guest session sync via OrchRoam",
            ])
            .output();

        let pull_out = run_git_with_token(&["pull", "--rebase", "origin", "HEAD"], tok, Some(&orch_dir))?;
        if !pull_out.status.success() {
            return Err(format!(
                "拉取云端更新失败，已中止清理以防丢失新记忆：\n{}",
                String::from_utf8_lossy(&pull_out.stderr)
            ));
        }
        let push_out = run_git_with_token(&["push", "origin", "HEAD"], tok, Some(&orch_dir))?;
        if !push_out.status.success() {
            return Err(format!(
                "推送云端失败，已中止清理以防丢失新记忆：\n{}",
                String::from_utf8_lossy(&push_out.stderr)
            ));
        }
        pushed = true;
    }

    // Remove ONLY `my-orchestrator` from mcp.json
    if mcp_path.is_file() {
        if let Ok(raw) = fs::read_to_string(&mcp_path) {
            if let Ok(mut data) = serde_json::from_str::<Value>(&raw) {
                if let Some(servers) = data.get_mut("mcpServers").and_then(|v| v.as_object_mut()) {
                    servers.remove(SERVER_KEY);
                }
                if let Ok(pretty) = serde_json::to_string_pretty(&data) {
                    let _ = fs::write(&mcp_path, pretty + "\n");
                }
            }
        }
    }

    let backup_path = std::env::temp_dir().join("orch-roam-mcp-backup.json");
    if backup_path.is_file() {
        let _ = fs::remove_file(&backup_path);
    }

    // Wipe temp directory only if inside system temp dir
    let temp_root = std::env::temp_dir()
        .canonicalize()
        .unwrap_or_else(|_| std::env::temp_dir());
    if orch_dir.exists() {
        let canon = orch_dir.canonicalize().unwrap_or_else(|_| orch_dir.clone());
        if canon.starts_with(&temp_root) {
            let _ = fs::remove_dir_all(&orch_dir);
        }
    }

    let msg = if pushed {
        "新记忆已安全推回云端，并已彻底卸载 my-orchestrator 且销毁本地临时目录！请顺手重启对方 WorkBuddy。"
    } else {
        "已彻底卸载 my-orchestrator 并销毁本地临时目录！对方电脑零残留，请顺手重启对方 WorkBuddy。"
    };

    Ok(ActionResult {
        ok: true,
        message: msg.to_string(),
        detail: String::new(),
    })
}
