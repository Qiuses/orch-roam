use crate::roam_ops::{find_cli, home_dir, open_external_url};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::io::Read;
use std::time::{Instant, Duration};
use std::thread;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SubHarnessInfo {
    pub id: String,
    pub display_name: String,
    pub binary: String,
    pub installed: bool,
    #[serde(default)]
    pub startup_issue: Option<String>,
    pub logged_in: bool,
    pub enabled: bool,
    pub is_current_host: bool,
    pub callable: bool,
    pub supports_acp: bool,
    pub strengths: String,
    pub install_url: String,
    pub account_url: String,
    #[serde(default)]
    pub models_hint: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CustomHarnessSpec {
    pub id: String,
    pub display_name: String,
    pub binary: String,
    pub args_template: Vec<String>,
    #[serde(default)]
    pub strengths: String,
    #[serde(default)]
    pub supports_acp: bool,
    #[serde(default)]
    pub install_url: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct HarnessPrefs {
    #[serde(default)]
    disabled: Vec<String>,
}

fn prefs_path() -> PathBuf {
    home_dir().join(".orchroam-harness-prefs.json")
}

fn load_disabled_set() -> HashSet<String> {
    let Ok(raw) = fs::read_to_string(prefs_path()) else {
        return HashSet::new();
    };
    let prefs: HarnessPrefs = serde_json::from_str(&raw).unwrap_or_default();
    prefs.disabled.into_iter().collect()
}

pub fn set_harness_enabled(harness_id: &str, enabled: bool) -> Result<(), String> {
    let id = normalize_host(harness_id);
    let mut set = load_disabled_set();
    if enabled {
        set.remove(&id);
    } else {
        set.insert(id);
    }
    let mut list: Vec<String> = set.into_iter().collect();
    list.sort();
    let body = serde_json::to_string_pretty(&HarnessPrefs { disabled: list })
        .map_err(|e| e.to_string())?;
    fs::write(prefs_path(), body + "\n").map_err(|e| format!("保存开关状态失败: {}", e))
}

pub fn is_harness_enabled(harness_id: &str) -> bool {
    !load_disabled_set().contains(&normalize_host(harness_id))
}

pub fn normalize_host(host: &str) -> String {
    match host.trim().to_lowercase().as_str() {
        "agy" | "antigravity" | "antigravity-ide" => "antigravity".to_string(),
        "codex" | "chatgpt" | "chatgpt-codex" => "codex".to_string(),
        "claude" | "claude-code" | "claude-desktop" => "claude".to_string(),
        "opencode" => "opencode".to_string(),
        "gemini" | "gemini-cli" => "gemini".to_string(),
        "workbuddy" | "" => "workbuddy".to_string(),
        other => other.to_string(),
    }
}

fn load_custom_specs(orch_home: &Path) -> Vec<CustomHarnessSpec> {
    let p = orch_home.join("harnesses.json");
    let Ok(raw) = fs::read_to_string(p) else {
        return Vec::new();
    };
    serde_json::from_str::<Vec<CustomHarnessSpec>>(&raw).unwrap_or_default()
}

fn enriched_path() -> String {

    #[cfg(not(target_os = "windows"))]
    {
        let mut parts: Vec<String> = std::env::var("PATH").unwrap_or_default()
            .split(':').filter(|p| p.starts_with('/')).map(String::from).collect();
        let h = home_dir();
        for p in [
            h.join(".local/bin").to_string_lossy().to_string(),
            h.join(".cargo/bin").to_string_lossy().to_string(),
            "/opt/homebrew/bin".to_string(),
            "/usr/local/bin".to_string(),
            "/usr/bin".to_string(),
            "/bin".to_string(),
        ] {
            if !parts.contains(&p) {
                parts.push(p);
            }
        }
        parts.join(":")
    }
    #[cfg(target_os = "windows")]
    {
        std::env::var("PATH").unwrap_or_default()
    }
}

/// Fast zero-subprocess (file-based) login status probe — NEVER spawns CLIs that might
/// re-load MCP configs and cause recursive fork bombs!
fn check_logged_in(id: &str, _bin: &Path) -> bool {
    let h = home_dir();
    match id {
        "codex" => {
            h.join(".codex/auth.json")
                .metadata()
                .map(|m| m.len() > 20)
                .unwrap_or(false)
                || std::env::var("OPENAI_API_KEY").is_ok()
        }
        "antigravity" => {
            // Antigravity stores user state/config under ~/.gemini/antigravity or ~/.gemini/config
            h.join(".gemini/antigravity").is_dir() || h.join(".gemini/config").is_dir()
        }
        "claude" => {
            h.join(".claude.json").is_file()
                || h.join(".claude").is_dir()
                || std::env::var("ANTHROPIC_API_KEY").is_ok()
        }
        "opencode" => {
            h.join(".local/share/opencode/auth.json").is_file()
                || h.join(".config/opencode/opencode.json").is_file()
        }
        "workbuddy" => h.join(".workbuddy").is_dir(),
        "gemini" => {
            h.join(".gemini/oauth_creds.json").is_file()
                || std::env::var("GEMINI_API_KEY").is_ok()
        }
        _ => true,
    }
}

/// Launch interactive login or switch-account flow in the OS terminal (macOS Terminal / Windows cmd).
pub fn launch_harness_auth(harness_id: &str, switch_account: bool) -> Result<String, String> {
    let id = normalize_host(harness_id);
    let shell_cmd = match (id.as_str(), switch_account) {
        ("codex", false) => "codex login",
        ("codex", true) => "codex logout && codex login",
        ("antigravity", false) => "agy",
        ("antigravity", true) => "agy",
        ("claude", false) => "claude login",
        ("claude", true) => "claude logout && claude login",
        ("opencode", _) => "opencode auth login",
        ("workbuddy", _) => "workbuddy login",
        ("gemini", _) => "gemini",
        _ => return Err(format!("暂不支持自动拉起 '{}' 的登录命令", id)),
    };

    // For Antigravity switch-account, also open account portal as helpful fallback
    if id == "antigravity" && switch_account {
        let _ = open_external_url("https://antigravity.google");
    }

    #[cfg(target_os = "macos")]
    {
        let script = format!(
            "tell application \"Terminal\"\n  activate\n  do script \"{}\"\nend tell",
            shell_cmd.replace('"', "\\\"")
        );
        Command::new("osascript")
            .args(["-e", &script])
            .spawn()
            .map_err(|e| format!("无法打开 Terminal: {}", e))?;
        Ok(format!(
            "已在终端打开 {} 命令（{}），完成登录后点「刷新状态」即可！",
            if switch_account { "切换账号" } else { "登录" },
            shell_cmd
        ))
    }
    #[cfg(target_os = "windows")]
    {
        Command::new("cmd")
            .args(["/C", "start", "cmd", "/K", shell_cmd])
            .spawn()
            .map_err(|e| format!("无法打开命令提示符: {}", e))?;
        Ok(format!(
            "已在终端打开 {} 命令（{}），完成登录后点「刷新状态」即可！",
            if switch_account { "切换账号" } else { "登录" },
            shell_cmd
        ))
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Ok(format!("请在终端运行：{}", shell_cmd))
    }
}

pub fn discover_sub_harnesses(orch_home: &Path, current_host: &str) -> Vec<SubHarnessInfo> {
    let host_norm = normalize_host(current_host);
    let disabled = load_disabled_set();

    let builtins = [
        (
            "antigravity",
            "Antigravity (agy)",
            "agy",
            true,
            "全模态阅读（图片/PDF/音视频）、深度架构设计、跨文件重构",
            "https://antigravity.google",
            "https://antigravity.google",
        ),
        (
            "codex",
            "OpenAI Codex CLI",
            "codex",
            false,
            "高速命令行采集、脚本批处理、定向编码实现、只读审查",
            "https://github.com/openai/codex",
            "https://chatgpt.com",
        ),
        (
            "claude",
            "Claude Code CLI",
            "claude",
            false,
            "高质量代码审查、深度重构、精准长文与技术写作",
            "https://docs.anthropic.com/en/docs/claude-code/overview",
            "https://claude.ai",
        ),
        (
            "opencode",
            "OpenCode CLI",
            "opencode",
            true,
            "开源多模型编码代理、兼容多 Provider",
            "https://opencode.ai",
            "https://opencode.ai",
        ),
        (
            "workbuddy",
            "WorkBuddy CLI",
            "workbuddy",
            false,
            "腾讯 WorkBuddy 代理引擎，复用其已配置工具、技能与连接器",
            "https://workbuddy.qq.com",
            "https://workbuddy.qq.com",
        ),
    ];

    let mut out = Vec::new();
    for (id, display, bin, acp, strengths, install_url, account_url) in builtins {
        let (bin_path, startup_issue) = if id == "codex" {
            match codex_binary() {
                Ok(path) => (Some(path), None),
                Err(e) => (find_cli(bin), Some(e)),
            }
        } else { (find_cli(bin), None) };
        let installed = bin_path.is_some();
        let logged_in = bin_path.as_deref().is_some_and(|p| check_logged_in(id, p));
        let enabled = !disabled.contains(id);
        let is_self = host_norm == id;
        out.push(SubHarnessInfo {
            id: id.to_string(),
            display_name: display.to_string(),
            binary: bin.to_string(),
            installed,
            logged_in,
            enabled,
            is_current_host: is_self,
            callable: installed && logged_in && enabled && !is_self && startup_issue.is_none(),
            startup_issue,
            supports_acp: acp,
            strengths: strengths.to_string(),
            install_url: install_url.to_string(),
            account_url: account_url.to_string(),
            models_hint: Vec::new(),
        });
    }

    for custom in load_custom_specs(orch_home) {
        if out.iter().any(|x| x.id == custom.id) {
            continue;
        }
        let installed = find_cli(&custom.binary).is_some();
        let enabled = !disabled.contains(&custom.id);
        let is_self = host_norm == custom.id;
        out.push(SubHarnessInfo {
            id: custom.id.clone(),
            display_name: custom.display_name,
            binary: custom.binary,
            startup_issue: None,
            installed,
            logged_in: installed,
            enabled,
            is_current_host: is_self,
            callable: installed && enabled && !is_self,
            supports_acp: custom.supports_acp,
            strengths: custom.strengths,
            install_url: custom.install_url,
            account_url: String::new(),
            models_hint: Vec::new(),
        });
    }

    out
}

// The npm shim resolves its optional dependency via process.arch. A translated
// host can select x64 even when a matching native Apple Silicon package exists.
#[cfg(any(target_os = "macos", test))]
fn mac_codex_entry(bin: &Path, prefer_arm: bool) -> Result<PathBuf, String> {
    let Ok(entry) = bin.canonicalize() else { return Ok(bin.into()) };
    if !entry.ends_with("@openai/codex/bin/codex.js") { return Ok(bin.into()); }
    let root = entry.parent().unwrap().parent().unwrap();
    let metadata = |dir: &Path| -> Option<Value> {
        serde_json::from_slice(&fs::read(dir.join("package.json")).ok()?).ok()
    };
    let Some(pkg) = metadata(root) else { return Ok(bin.into()) };
    if pkg["name"] != "@openai/codex" { return Ok(bin.into()); }
    let Some(version) = pkg["version"].as_str() else { return Ok(bin.into()) };
    let mut known_layout = false;
    for (arch, triple) in [("arm64","aarch64"), ("x64","x86_64")] {
        let package = format!("codex-darwin-{arch}");
        for dir in [root.join("node_modules/@openai").join(&package), root.parent().unwrap().join(&package)] {
            let Some(platform) = metadata(&dir) else { continue };
            if platform["version"] != format!("{version}-darwin-{arch}") { continue; }
            let native = dir.join(format!("vendor/{triple}-apple-darwin/bin/codex"));
            if native.is_file() {
                known_layout = true;
                if prefer_arm == (arch == "arm64") { return Ok(native); }
            }
        }
    }
    // Unknown layouts (including older vendor trees) keep the official launcher.
    if !known_layout && !root.join("vendor").exists()
        && pkg["optionalDependencies"]["@openai/codex-darwin-arm64"].is_string()
        && !root.ancestors().any(|p| ["arm64","x64"].iter().any(|arch|
            p.join(format!("node_modules/@openai/codex-darwin-{arch}/package.json")).is_file()))
    {
        return Err("Codex 缺少 macOS 原生依赖。请在对应宿主检查 node -p process.arch 和 Codex 安装路径，按原安装方式补齐依赖，或设置 ORCHROAM_CODEX_BIN 指向原生程序。".into());
    }
    Ok(bin.into())
}

pub fn codex_binary() -> Result<PathBuf, String> {
    if let Some(path) = std::env::var_os("ORCHROAM_CODEX_BIN") {
        let path = PathBuf::from(path);
        if !path.is_absolute() || !path.is_file() {
            return Err("ORCHROAM_CODEX_BIN 必须指向现有 Codex 可执行文件的绝对路径".into());
        }
        return Ok(path);
    }
    let bin = find_cli("codex").ok_or_else(|| "本机未安装 codex".to_string())?;
    #[cfg(target_os = "macos")]
    {
        let arm = cfg!(target_arch="aarch64") || *TRANSLATED.get_or_init(|| {
            Command::new("/usr/sbin/sysctl").args(["-n", "hw.optional.arm64"])
                .output().is_ok_and(|o| o.status.success() && o.stdout.starts_with(b"1"))
        });
        static TRANSLATED: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
        mac_codex_entry(&bin, arm)
    }
    #[cfg(not(target_os = "macos"))]
    Ok(bin)
}

pub fn list_models_for_harness(harness_id: &str) -> Result<String, String> {
    match normalize_host(harness_id).as_str() {
        "antigravity" => {
            let bin = find_cli("agy").ok_or_else(|| "本机未安装 agy".to_string())?;
            run_capture(&bin, &["models"], None)
        }
        "codex" => {
            let bin = codex_binary()?;
            let raw = run_capture(&bin, &["debug", "models"], None)?;
            if let Ok(val) = serde_json::from_str::<Value>(&raw) {
                if let Some(arr) = val.get("models").and_then(|v| v.as_array()) {
                    let mut lines = Vec::new();
                    for m in arr {
                        let slug = m.get("slug").and_then(|v| v.as_str()).unwrap_or("");
                        let vis = m.get("visibility").and_then(|v| v.as_str()).unwrap_or("");
                        let name = m.get("display_name").and_then(|v| v.as_str()).unwrap_or("");
                        if !slug.is_empty() && vis == "list" {
                            lines.push(format!("{}\t{}", slug, name));
                        }
                    }
                    if !lines.is_empty() {
                        return Ok(lines.join("\n"));
                    }
                }
            }
            Ok(raw)
        }
        other => Ok(format!(
            "{} 暂不支持免推理列出模型，请直接通过 orch_delegate_sub_harness 指定模型名或使用其默认模型。",
            other
        )),
    }
}

#[derive(Default)]
pub struct Dispatch<'a> {
    pub job_id: Option<&'a str>,
    pub quick: bool,
    pub spawn_ms: Option<i64>,
    pub first_output_ms: Option<i64>,
}

#[allow(clippy::too_many_arguments)]
pub fn delegate_to_sub_harness(
    orch_home: &Path,
    current_host: &str,
    harness_id: &str,
    prompt: &str,
    model: Option<&str>,
    cwd: Option<&str>,
    readonly: bool,
    dispatch: &mut Dispatch,
) -> Result<String, String> {
    let target = normalize_host(harness_id);
    let host_norm = normalize_host(current_host);

    if harness_id.trim().is_empty() {
        return Err("缺少委派目标 harness".into());
    }
    if target == host_norm {
        return Err(format!(
            "防递归保护已拦截：当前主控本身就是 '{}'，禁止自我调用 '{}'！请选择其他可用子 Harness。",
            host_norm, target
        ));
    }
    if !is_harness_enabled(&target) {
        return Err(format!(
            "子 Harness '{}' 已被用户在 OrchRoam 面板手动关闭，禁止调用。",
            target
        ));
    }
    if prompt.trim().is_empty() {
        return Err("prompt 不能为空".to_string());
    }

    let requested = cwd
        .filter(|s| !s.trim().is_empty())
        .map(PathBuf::from)
        .unwrap_or_else(|| orch_home.to_path_buf());

    let workdir = if requested.is_absolute() {
        requested
    } else {
        std::env::current_dir().map_err(|e| e.to_string())?.join(requested)
    };
    if !workdir.is_dir() {
        return Err("工作目录不存在，已停止委派。请检查 cwd 或重新挂载仓库。".into());
    }
    if dispatch.quick && (target != "codex" || !readonly) {
        return Err("quick 仅适用于 Codex 只读委派".into());
    }
    match target.as_str() {
        "antigravity" => {
            let bin = find_cli("agy").ok_or_else(|| "本机未安装 agy".to_string())?;
            let mut args: Vec<String> = vec!["--disable-slash-commands".into()];
            if readonly {
                args.extend(["--mode".into(), "plan".into()]);
            }
            if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
                args.extend(["--model".into(), m.trim().to_string()]);
            }
            args.push(format!("--print={prompt}"));
            let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
            execute(&bin, &refs, Some(&workdir), dispatch)
        }
        "codex" => {
            let bin = codex_binary()?;
            let sandbox = if readonly { "read-only" } else { "workspace-write" };
            let mut args: Vec<String> = vec![
                "exec".into(),
                "--sandbox".into(),
                sandbox.into(),
                "--skip-git-repo-check".into(),
                "-C".into(),
                workdir.to_string_lossy().to_string(),
            ];
            if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
                args.extend(["--model".into(), m.trim().to_string()]);
            }
            if dispatch.quick {
                args.extend(["--ephemeral".into(), "-c".into(), r#"model_reasoning_effort="low""#.into()]);
            }
            args.push("--".into());
            args.push(prompt.to_string());
            let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
            execute(&bin, &refs, Some(&workdir), dispatch)
        }
        "claude" => {
            let bin = find_cli("claude").ok_or_else(|| "本机未安装 claude CLI".to_string())?;
            let mut args: Vec<String> = vec!["-p".into(), "--output-format".into(), "text".into()];
            if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
                args.extend(["--model".into(), m.trim().to_string()]);
            }
            args.push(prompt.to_string());
            let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
            execute(&bin, &refs, Some(&workdir), dispatch)
        }
        "opencode" => {
            let bin = find_cli("opencode").ok_or_else(|| "本机未安装 opencode CLI".to_string())?;
            let mut args: Vec<String> = vec!["run".into()];
            if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
                args.extend(["--model".into(), m.trim().to_string()]);
            }
            args.push(prompt.to_string());
            let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
            execute(&bin, &refs, Some(&workdir), dispatch)
        }
        "workbuddy" => {
            let bin = find_cli("workbuddy").ok_or_else(|| "本机未安装 workbuddy CLI".to_string())?;
            let mut args: Vec<String> = vec!["-p".into()];
            if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
                args.extend(["--model".into(), m.trim().to_string()]);
            }
            args.push(prompt.to_string());
            let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
            execute(&bin, &refs, Some(&workdir), dispatch)
        }
        "gemini" => {
            let bin = find_cli("gemini").ok_or_else(|| "本机未安装 gemini CLI".to_string())?;
            let mut args: Vec<String> = vec!["-p".into(), prompt.to_string()];
            if let Some(m) = model.filter(|s| !s.trim().is_empty()) {
                args.splice(0..0, ["-m".into(), m.trim().to_string()]);
            }
            let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
            execute(&bin, &refs, Some(&workdir), dispatch)
        }
        _ => {
            let customs = load_custom_specs(orch_home);
            if let Some(spec) = customs.into_iter().find(|c| c.id == target) {
                let bin = find_cli(&spec.binary)
                    .ok_or_else(|| format!("自定义子 Harness '{}' 依赖命令 '{}' 未安装", target, spec.binary))?;
                let args: Vec<String> = spec
                    .args_template
                    .into_iter()
                    .map(|a| {
                        a.replace("{{prompt}}", prompt)
                            .replace("{{model}}", model.unwrap_or(""))
                            .replace("{{cwd}}", &workdir.to_string_lossy())
                    })
                    .filter(|a| !a.is_empty())
                    .collect();
                let refs: Vec<&str> = args.iter().map(|s| s.as_str()).collect();
                return execute(&bin, &refs, Some(&workdir), dispatch);
            }
            Err(format!("未知的子 Harness：'{}'。请先调用 orch_list_sub_harnesses 查看可用列表。", target))
        }
    }
}

pub fn format_sub_harnesses_summary(orch_home: &Path, current_host: &str) -> Value {
    let list = discover_sub_harnesses(orch_home, current_host);
    let callable_ids: Vec<String> = list.iter().filter(|h| h.callable).map(|h| h.id.clone()).collect();
    json!({
        "current_host": normalize_host(current_host),
        "callable_sub_harnesses": callable_ids,
        "all_harnesses": list
    })
}

fn run_capture(bin: &Path, args: &[&str], cwd: Option<&Path>) -> Result<String, String> {
    execute(bin, args, cwd, &mut Dispatch::default())
}

fn execute(bin: &Path, args: &[&str], cwd: Option<&Path>, dispatch: &mut Dispatch) -> Result<String, String> {
    let mut cmd = Command::new(bin);
    if let Some(dir) = cwd { cmd.current_dir(dir); }
    cmd.env("PATH", enriched_path());
    cmd.env("PYTHONUTF8", "1");
    cmd.env("ORCH_ROAM_NO_RECURSION", "1");
    cmd.env("CODEX_MCP_IGNORE_USER_CONFIG", "1");
    let start = Instant::now();
    let mut child = cmd.args(args).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped())
        .spawn().map_err(|e| format!("启动 {} 失败: {}", bin.display(), e))?;
    dispatch.spawn_ms = Some(start.elapsed().as_millis() as i64);
    // Drain both pipes while waiting. The first stdout byte is not necessarily a model token.
    let mut stdout = child.stdout.take().unwrap();
    let mut stderr = child.stderr.take().unwrap();
    let output = thread::spawn(move || -> std::io::Result<_> {
        let mut bytes = [0; 4096];
        let n = stdout.read(&mut bytes)?;
        let first = (n > 0).then(|| start.elapsed().as_millis() as i64);
        let mut buf = bytes[..n].to_vec();
        stdout.read_to_end(&mut buf)?;
        Ok((buf, first))
    });
    let errors = thread::spawn(move || {
        let mut buf = Vec::new();
        stderr.read_to_end(&mut buf).map(|_| buf)
    });
    if let Some(id) = dispatch.job_id {
        while let Ok(None) = child.try_wait() {
            if crate::jobs::cancel_requested(id) {
                let _ = child.kill();
                break;
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    let status = child.wait().map_err(|e| e.to_string())?;
    let (stdout, first) = output.join().map_err(|_| "读取输出失败")?.map_err(|e| e.to_string())?;
    dispatch.first_output_ms = first;
    let stderr = errors.join().map_err(|_| "读取错误流失败")?.map_err(|e| e.to_string())?;
    let stdout = String::from_utf8_lossy(&stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&stderr).trim().to_string();
    if status.success() {
        if stdout.is_empty() { return Err("CLI 已退出但未返回结果，请检查登录状态和参数。".into()); }
        return Ok(stdout);
    }
    let body = if stderr.is_empty() { stdout } else { stderr };
    if body.contains("Missing optional dependency @openai/codex-") {
        return Err("Codex 缺少原生依赖，请核对该宿主的 Node 架构与 Codex 路径，按原方式修复安装或指定 ORCHROAM_CODEX_BIN。".into());
    }
    Err(format!("exit={:?}\n{}", status.code(), body))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mac_npm_resolves_matching_platform_or_reports_missing_install() {
        let tmp = std::env::temp_dir().join(crate::jobs::gen_id("orch-cli"));
        let root = tmp.join("node_modules/@openai/codex");
        let entry = root.join("bin/codex.js");
        fs::create_dir_all(entry.parent().unwrap()).unwrap();
        fs::write(&entry, "").unwrap();
        fs::write(root.join("package.json"), json!({
            "name":"@openai/codex", "version":"1.0.0",
            "optionalDependencies":{"@openai/codex-darwin-arm64":"1.0.0"}
        }).to_string()).unwrap();
        assert!(mac_codex_entry(&entry, true).unwrap_err().contains("原生依赖"));
        for (pkg, triple, arm) in [("arm64","aarch64",true), ("x64","x86_64",false)] {
            let dependency = root.join(format!("node_modules/@openai/codex-darwin-{pkg}"));
            let metadata = dependency.join("package.json");
            let native = dependency.join(format!("vendor/{triple}-apple-darwin/bin/codex"));
            fs::create_dir_all(native.parent().unwrap()).unwrap();
            fs::write(&native, "").unwrap();
            fs::write(&metadata, "{}").unwrap();
            assert_eq!(mac_codex_entry(&entry, arm).unwrap(), entry);
            fs::write(metadata, json!({"version":format!("1.0.0-darwin-{pkg}")}).to_string()).unwrap();
            assert_eq!(mac_codex_entry(&entry, arm).unwrap(), native.canonicalize().unwrap());
        }
        fs::remove_dir_all(tmp).unwrap();
    }
}
