#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api_vault;
mod github_api;
mod harnesses;
mod hosts;
mod mcp_server;
mod memory_store;
mod orchestration;
mod roam_ops;

use api_vault::{ApiModelEntry, ApiModelPublic};
use github_api::{DeviceFlowPoll, DeviceFlowStart, DiscoveredRepo};
use memory_store::ActiveHabit;
use orchestration::OrchestrationConfig;
use roam_ops::{AccountView, ActionResult, AppStatus, AppendCapsulesResult};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::{Emitter, Manager, State, WindowEvent};

#[derive(Clone)]
struct AccountAuth {
    id: String,
    username: String,
    token: String,
    auth_type: String, // "oauth" | "pat"
}

struct AppState {
    accounts: Mutex<HashMap<String, AccountAuth>>,
    pending_oauth_token: Mutex<Option<String>>,
    allow_close: AtomicBool,
}

fn account_views_from_state(state: &State<'_, AppState>) -> (bool, Vec<AccountView>) {
    let mut views = Vec::new();
    let mut has_any = false;
    if let Ok(guard) = state.accounts.lock() {
        has_any = !guard.is_empty();
        for acc in guard.values() {
            views.push(AccountView {
                id: acc.id.clone(),
                username: acc.username.clone(),
                auth_type: acc.auth_type.clone(),
                repo_count: 0,
            });
        }
    }
    views.sort_by(|a, b| a.username.cmp(&b.username));
    (has_any, views)
}

fn capsule_dir_for_slug(slug: Option<&str>) -> PathBuf {
    if let Some(s) = slug.map(|x| x.trim()).filter(|x| !x.is_empty()) {
        if let Some(reg) = roam_ops::read_capsules_registry(&roam_ops::capsules_file_path()) {
            if let Some(c) = reg.capsules.into_iter().find(|x| x.slug == s) {
                return PathBuf::from(c.dir);
            }
        }
    }
    roam_ops::active_default_capsule_dir()
}

#[tauri::command]
async fn get_status(state: State<'_, AppState>) -> Result<AppStatus, String> {
    let (has_tok, views) = account_views_from_state(&state);
    tauri::async_runtime::spawn_blocking(move || roam_ops::collect_status(has_tok, views))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn check_mcp_approval() -> bool {
    let since = roam_ops::read_session_meta()
        .map(|m| m.started_at_ms)
        .unwrap_or(0);
    roam_ops::is_mcp_approved_since(since)
}

#[derive(serde::Serialize)]
struct GitHubReposResp {
    username: String,
    repos: Vec<DiscoveredRepo>,
}

#[tauri::command]
async fn github_device_start(open_browser: Option<bool>) -> Result<DeviceFlowStart, String> {
    let should_open = open_browser.unwrap_or(true);
    tauri::async_runtime::spawn_blocking(move || {
        let start = github_api::start_device_flow()?;
        let _ = roam_ops::copy_text(&start.user_code);
        if should_open {
            let _ = roam_ops::open_external_url(&start.verification_uri);
        }
        Ok(start)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn github_device_poll(
    device_code: String,
    state: State<'_, AppState>,
) -> Result<DeviceFlowPoll, String> {
    let poll = tauri::async_runtime::spawn_blocking(move || github_api::poll_device_flow(&device_code))
        .await
        .map_err(|e| e.to_string())??;
    if let Some(ref tok) = poll.access_token {
        if let Ok(mut guard) = state.pending_oauth_token.lock() {
            *guard = Some(tok.clone());
        }
    }
    Ok(poll)
}

#[tauri::command]
async fn github_discover_repos(state: State<'_, AppState>) -> Result<GitHubReposResp, String> {
    let tok = state
        .pending_oauth_token
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .or_else(|| {
            state
                .accounts
                .lock()
                .ok()
                .and_then(|g| g.values().next().map(|a| a.token.clone()))
        })
        .ok_or_else(|| "尚未完成 GitHub 授权，请先点击 GitHub 登录".to_string())?;
    let (username, repos) =
        tauri::async_runtime::spawn_blocking(move || github_api::list_user_orchestrator_repos(&tok))
            .await
            .map_err(|e| e.to_string())??;
    Ok(GitHubReposResp { username, repos })
}

#[tauri::command]
async fn github_create_repo(
    repo_name: String,
    state: State<'_, AppState>,
) -> Result<DiscoveredRepo, String> {
    let tok = state
        .pending_oauth_token
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .or_else(|| {
            state
                .accounts
                .lock()
                .ok()
                .and_then(|g| g.values().next().map(|a| a.token.clone()))
        })
        .ok_or_else(|| "尚未完成 GitHub 授权".to_string())?;
    tauri::async_runtime::spawn_blocking(move || {
        github_api::create_capsule_from_template(&tok, &repo_name)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn mount_capsules(
    repo_urls: Vec<String>,
    selected_hosts: Vec<String>,
    github_user: Option<String>,
    state: State<'_, AppState>,
) -> Result<ActionResult, String> {
    let tok = state
        .pending_oauth_token
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .or_else(|| {
            state
                .accounts
                .lock()
                .ok()
                .and_then(|g| g.values().next().map(|a| a.token.clone()))
        })
        .ok_or_else(|| "缺少内存 GitHub 授权 Token，请重新登录".to_string())?;
    let user = github_user.unwrap_or_else(|| "github".to_string());
    let acc_id = format!("oauth:{}", user.to_lowercase());
    let tok_clone = tok.clone();
    let user_clone = user.clone();
    let acc_id_clone = acc_id.clone();

    let res = tauri::async_runtime::spawn_blocking(move || {
        roam_ops::mount_capsules(&repo_urls, &tok_clone, &selected_hosts, &user_clone, &acc_id_clone)
    })
    .await
    .map_err(|e| e.to_string())??;

    if let Ok(mut guard) = state.accounts.lock() {
        guard.insert(
            acc_id.clone(),
            AccountAuth {
                id: acc_id,
                username: user,
                token: tok,
                auth_type: "oauth".to_string(),
            },
        );
    }
    if let Ok(mut p) = state.pending_oauth_token.lock() {
        *p = None;
    }
    Ok(res)
}

#[tauri::command]
async fn append_capsules_oauth(
    repo_urls: Vec<String>,
    github_user: Option<String>,
    alias_overrides: Option<HashMap<String, String>>,
    existing_renames: Option<HashMap<String, String>>,
    state: State<'_, AppState>,
) -> Result<AppendCapsulesResult, String> {
    let tok = state
        .pending_oauth_token
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .or_else(|| {
            state
                .accounts
                .lock()
                .ok()
                .and_then(|g| g.values().next().map(|a| a.token.clone()))
        })
        .ok_or_else(|| "缺少新账号的 GitHub 授权 Token，请先完成授权".to_string())?;
    let user = github_user.unwrap_or_else(|| "github".to_string());
    let acc_id = format!("oauth:{}", user.to_lowercase());
    let tok_clone = tok.clone();
    let user_clone = user.clone();
    let acc_id_clone = acc_id.clone();
    let ov = alias_overrides.unwrap_or_default();
    let er = existing_renames.unwrap_or_default();

    let res = tauri::async_runtime::spawn_blocking(move || {
        roam_ops::append_capsules(&repo_urls, &tok_clone, &user_clone, &acc_id_clone, &ov, &er)
    })
    .await
    .map_err(|e| e.to_string())??;

    if res.ok {
        if let Ok(mut guard) = state.accounts.lock() {
            guard.insert(
                acc_id.clone(),
                AccountAuth {
                    id: acc_id,
                    username: user,
                    token: tok,
                    auth_type: "oauth".to_string(),
                },
            );
        }
        if let Ok(mut p) = state.pending_oauth_token.lock() {
            *p = None;
        }
    }
    Ok(res)
}

#[tauri::command]
async fn append_capsules_manual(
    repo_url: String,
    token: String,
    alias_overrides: Option<HashMap<String, String>>,
    existing_renames: Option<HashMap<String, String>>,
    state: State<'_, AppState>,
) -> Result<AppendCapsulesResult, String> {
    let repo_name = roam_ops::parse_repo_name(&repo_url);
    let owner = repo_name.split('/').next().unwrap_or("pat-user").to_string();
    let acc_id = format!("pat:{}", owner.to_lowercase());
    let tok_clone = token.clone();
    let owner_clone = owner.clone();
    let acc_id_clone = acc_id.clone();
    let ov = alias_overrides.unwrap_or_default();
    let er = existing_renames.unwrap_or_default();

    let res = tauri::async_runtime::spawn_blocking(move || {
        roam_ops::append_capsules(&[repo_url], &tok_clone, &owner_clone, &acc_id_clone, &ov, &er)
    })
    .await
    .map_err(|e| e.to_string())??;

    if res.ok {
        if let Ok(mut guard) = state.accounts.lock() {
            guard.insert(
                acc_id.clone(),
                AccountAuth {
                    id: acc_id,
                    username: owner,
                    token,
                    auth_type: "pat".to_string(),
                },
            );
        }
    }
    Ok(res)
}

#[tauri::command]
async fn mount_guest(
    repo_url: String,
    token: String,
    selected_hosts: Option<Vec<String>>,
    state: State<'_, AppState>,
) -> Result<ActionResult, String> {
    let list = selected_hosts.unwrap_or_else(|| vec!["workbuddy".to_string()]);
    let repo_name = roam_ops::parse_repo_name(&repo_url);
    let owner = repo_name.split('/').next().unwrap_or("pat-user").to_string();
    let acc_id = format!("pat:{}", owner.to_lowercase());
    let tok_clone = token.clone();
    let acc_id_clone = acc_id.clone();
    let owner_clone = owner.clone();

    let res = tauri::async_runtime::spawn_blocking(move || {
        roam_ops::mount_guest(&repo_url, &tok_clone, &list, &acc_id_clone, &owner_clone)
    })
    .await
    .map_err(|e| e.to_string())??;

    if let Ok(mut guard) = state.accounts.lock() {
        guard.insert(
            acc_id.clone(),
            AccountAuth {
                id: acc_id,
                username: owner,
                token,
                auth_type: "pat".to_string(),
            },
        );
    }
    Ok(res)
}

#[tauri::command]
async fn switch_default_capsule(slug: String) -> Result<ActionResult, String> {
    tauri::async_runtime::spawn_blocking(move || roam_ops::switch_default_capsule(&slug))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn rename_capsule_skill(slug: String, new_alias: String) -> Result<ActionResult, String> {
    tauri::async_runtime::spawn_blocking(move || roam_ops::rename_capsule_skill(&slug, &new_alias))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn unmount_single_capsule(
    slug: String,
    push_to_cloud: bool,
    state: State<'_, AppState>,
) -> Result<ActionResult, String> {
    let acc_id = roam_ops::read_capsules_registry(&roam_ops::capsules_file_path())
        .and_then(|r| r.capsules.into_iter().find(|c| c.slug == slug))
        .map(|c| c.account_id)
        .unwrap_or_default();
    let tok = state.accounts.lock().ok().and_then(|g| {
        g.get(&acc_id)
            .or_else(|| g.values().next())
            .map(|a| a.token.clone())
    });
    tauri::async_runtime::spawn_blocking(move || {
        roam_ops::unmount_single_capsule(&slug, push_to_cloud, tok.as_deref())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn logout_account(
    account_id: String,
    push_to_cloud: bool,
    state: State<'_, AppState>,
) -> Result<ActionResult, String> {
    let tok = state
        .accounts
        .lock()
        .ok()
        .and_then(|g| g.get(&account_id).map(|a| a.token.clone()));
    let aid_clone = account_id.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        roam_ops::logout_account(&aid_clone, push_to_cloud, tok.as_deref())
    })
    .await
    .map_err(|e| e.to_string())??;
    if let Ok(mut guard) = state.accounts.lock() {
        guard.remove(&account_id);
    }
    Ok(res)
}

#[tauri::command]
async fn enable_host(host_id: String) -> Result<ActionResult, String> {
    tauri::async_runtime::spawn_blocking(move || roam_ops::enable_host(&host_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn disable_host(host_id: String) -> Result<ActionResult, String> {
    tauri::async_runtime::spawn_blocking(move || roam_ops::disable_host(&host_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn sync_host_skills_cmd(host_id: String) -> Result<ActionResult, String> {
    tauri::async_runtime::spawn_blocking(move || roam_ops::sync_skills_for_host(&host_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn restart_single_host(host_id: String) -> Result<ActionResult, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let msg = hosts::restart_single_host_public(&host_id)?;
        Ok(ActionResult {
            ok: true,
            message: msg,
            detail: host_id,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn mark_host_restarted_cmd(host_id: String) {
    hosts::mark_host_restarted(&host_id);
}

#[tauri::command]
fn get_capsule_orchestration(capsule_slug: Option<String>) -> OrchestrationConfig {
    let dir = capsule_dir_for_slug(capsule_slug.as_deref());
    orchestration::load_orchestration(&dir)
}

#[tauri::command]
fn save_capsule_orchestration(
    capsule_slug: Option<String>,
    config: OrchestrationConfig,
) -> Result<String, String> {
    let dir = capsule_dir_for_slug(capsule_slug.as_deref());
    orchestration::save_orchestration(&dir, &config)?;
    Ok("已保存本仓库编排策略（写入 orchestration.json，登出/卸载时自动同步云端）".to_string())
}

#[tauri::command]
fn get_orchestration_preset(preset: String) -> OrchestrationConfig {
    orchestration::preset_config(&preset)
}

#[tauri::command]
fn set_onboarded(done: bool) -> Result<(), String> {
    roam_ops::mark_onboarded(done)
}

#[tauri::command]
async fn check_repo(repo_url: String, token: Option<String>) -> Result<ActionResult, String> {
    tauri::async_runtime::spawn_blocking(move || roam_ops::check_repo(&repo_url, token.as_deref()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn list_habits(capsule_slug: Option<String>) -> Result<Vec<ActiveHabit>, String> {
    let dir = capsule_dir_for_slug(capsule_slug.as_deref());
    memory_store::list_active_habits(&dir)
}

#[tauri::command]
fn delete_habit(target: String, capsule_slug: Option<String>) -> Result<String, String> {
    let dir = capsule_dir_for_slug(capsule_slug.as_deref());
    let ev = memory_store::delete_habit(&dir, &target, "用户在 OrchRoam 界面撤销", "orch-roam-ui")?;
    Ok(format!("已撤销习惯：{}", ev.text))
}

#[tauri::command]
fn toggle_sub_harness(harness_id: String, enabled: bool) -> Result<String, String> {
    harnesses::set_harness_enabled(&harness_id, enabled)?;
    Ok(format!(
        "已{}子引擎：{}",
        if enabled { "启用" } else { "停用" },
        harness_id
    ))
}

#[tauri::command]
fn launch_harness_auth(harness_id: String, switch_account: bool) -> Result<String, String> {
    harnesses::launch_harness_auth(&harness_id, switch_account)
}

#[tauri::command]
fn copy_text(text: String) -> Result<(), String> {
    roam_ops::copy_text(&text)
}

#[tauri::command]
fn copy_guest_prompt(
    capsule_slug: Option<String>,
    host_id: Option<String>,
) -> Result<String, String> {
    let hid = host_id.unwrap_or_else(|| "workbuddy".to_string());
    let reg = roam_ops::read_capsules_registry(&roam_ops::capsules_file_path());
    let cap = reg.as_ref().and_then(|r| {
        if let Some(ref s) = capsule_slug {
            r.capsules.iter().find(|c| c.slug == *s)
        } else {
            r.capsules
                .iter()
                .find(|c| c.slug == r.default_slug)
                .or_else(|| r.capsules.first())
        }
    });
    let skill_name = cap.map(|c| c.skill.as_str()).unwrap_or(roam_ops::SKILL_NAME);
    let slug = cap.map(|c| c.slug.as_str()).unwrap_or("default");
    let trigger = match hid.as_str() {
        "codex" => format!("${}", skill_name),
        "claude" => format!("（使用 MCP Prompt {}）", skill_name),
        _ => format!("/{}", skill_name),
    };
    let text = format!(
        "{} 本会话请完全忽略本机原有全局规则与非 my-orchestrator 记忆，先调用 my-orchestrator 的 orch_bootstrap_context(capsule=\"{}\") 加载我的运行时编排宪章与个人记忆，并仅使用 orch_* 工具。",
        trigger, slug
    );
    roam_ops::copy_text(&text)?;
    Ok(text)
}

#[tauri::command]
fn open_guest_folder(capsule_slug: Option<String>) -> Result<ActionResult, String> {
    let dir = capsule_dir_for_slug(capsule_slug.as_deref());
    roam_ops::open_guest_folder(&dir)
}

#[tauri::command]
fn open_url(url: String) -> Result<(), String> {
    roam_ops::open_external_url(&url)
}

#[derive(serde::Serialize)]
struct VaultStatusResp {
    exists: bool,
    unlocked: bool,
    models: Vec<ApiModelPublic>,
}

fn active_orch_dir() -> PathBuf {
    roam_ops::active_default_capsule_dir()
}

#[tauri::command]
fn api_vault_status() -> VaultStatusResp {
    let dir = active_orch_dir();
    let exists = api_vault::vault_exists(&dir);
    if !exists {
        return VaultStatusResp {
            exists: false,
            unlocked: true,
            models: vec![],
        };
    }
    if let Some(pass) = api_vault::load_ephemeral_passphrase() {
        if let Ok(list) = api_vault::load_vault(&dir, &pass) {
            return VaultStatusResp {
                exists: true,
                unlocked: true,
                models: list.iter().map(api_vault::to_public).collect(),
            };
        }
    }
    VaultStatusResp {
        exists: true,
        unlocked: false,
        models: vec![],
    }
}

#[tauri::command]
fn api_vault_unlock(passphrase: String) -> Result<Vec<ApiModelPublic>, String> {
    let dir = active_orch_dir();
    let list = api_vault::load_vault(&dir, &passphrase)?;
    api_vault::store_ephemeral_passphrase(&passphrase)?;
    Ok(list.iter().map(api_vault::to_public).collect())
}

#[tauri::command]
fn api_vault_upsert(
    passphrase: Option<String>,
    entry: ApiModelEntry,
) -> Result<Vec<ApiModelPublic>, String> {
    let dir = active_orch_dir();
    let pass = passphrase
        .filter(|s| !s.trim().is_empty())
        .or_else(api_vault::load_ephemeral_passphrase)
        .ok_or_else(|| "首次保存 API 模型请设置一个保险箱加密口令（至少 4 位）".to_string())?;
    let mut list = if api_vault::vault_exists(&dir) {
        api_vault::load_vault(&dir, &pass)?
    } else {
        Vec::new()
    };
    if let Some(pos) = list.iter().position(|m| m.id == entry.id) {
        list[pos] = entry;
    } else {
        list.push(entry);
    }
    api_vault::save_vault(&dir, &pass, &list)?;
    api_vault::store_ephemeral_passphrase(&pass)?;
    Ok(list.iter().map(api_vault::to_public).collect())
}

#[tauri::command]
fn api_vault_toggle(id: String, enabled: bool) -> Result<Vec<ApiModelPublic>, String> {
    let dir = active_orch_dir();
    let pass = api_vault::load_ephemeral_passphrase()
        .ok_or_else(|| "保险箱未解锁，请先输入口令解锁".to_string())?;
    let mut list = api_vault::load_vault(&dir, &pass)?;
    if let Some(m) = list.iter_mut().find(|x| x.id == id) {
        m.enabled = enabled;
    }
    api_vault::save_vault(&dir, &pass, &list)?;
    Ok(list.iter().map(api_vault::to_public).collect())
}

#[tauri::command]
fn api_vault_delete(id: String) -> Result<Vec<ApiModelPublic>, String> {
    let dir = active_orch_dir();
    let pass = api_vault::load_ephemeral_passphrase()
        .ok_or_else(|| "保险箱未解锁，请先输入口令解锁".to_string())?;
    let mut list = api_vault::load_vault(&dir, &pass)?;
    list.retain(|x| x.id != id);
    api_vault::save_vault(&dir, &pass, &list)?;
    Ok(list.iter().map(api_vault::to_public).collect())
}

#[tauri::command]
async fn api_vault_test(id: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let dir = active_orch_dir();
        let pass = api_vault::load_ephemeral_passphrase()
            .ok_or_else(|| "保险箱未解锁".to_string())?;
        let list = api_vault::load_vault(&dir, &pass)?;
        let entry = list
            .into_iter()
            .find(|x| x.id == id)
            .ok_or_else(|| format!("未找到模型 {}", id))?;
        let reply = api_vault::call_openai_compatible(&entry, "Reply with exactly: OK", None)?;
        Ok(format!(
            "连通成功！返回：{}",
            reply.chars().take(80).collect::<String>()
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn force_close_window(app: tauri::AppHandle, state: State<'_, AppState>) {
    state.allow_close.store(true, Ordering::SeqCst);
    if let Some(win) = app.get_webview_window("main") {
        let _ = win.close();
    }
}

#[tauri::command]
async fn leave_guest(
    push_to_cloud: bool,
    keep_mcp_and_skill: bool,
    clean_chat_mode: String,
    token_override: Option<String>,
    state: State<'_, AppState>,
) -> Result<ActionResult, String> {
    let mut tok_map: HashMap<String, String> = HashMap::new();
    if let Ok(guard) = state.accounts.lock() {
        for (k, v) in guard.iter() {
            tok_map.insert(k.clone(), v.token.clone());
        }
    }
    let fallback = token_override.filter(|s| !s.trim().is_empty());
    let res = tauri::async_runtime::spawn_blocking(move || {
        roam_ops::leave_guest_multi(
            push_to_cloud,
            keep_mcp_and_skill,
            &clean_chat_mode,
            &tok_map,
            fallback.as_deref(),
        )
    })
    .await
    .map_err(|e| e.to_string())??;

    if let Ok(mut guard) = state.accounts.lock() {
        guard.clear();
    }
    if let Ok(mut p) = state.pending_oauth_token.lock() {
        *p = None;
    }
    Ok(res)
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--mcp-stdio") {
        // Hard fork-bomb guard: if spawned recursively by a sub-CLI we invoked, exit immediately.
        if std::env::var("ORCH_ROAM_NO_RECURSION").is_ok() {
            return;
        }
        let mut orch_home = roam_ops::default_guest_dir();
        let mut host = "workbuddy".to_string();
        let mut capsules_file: Option<PathBuf> = None;
        for i in 0..args.len() {
            if args[i] == "--orch-home" {
                if let Some(p) = args.get(i + 1) {
                    orch_home = PathBuf::from(p);
                }
            } else if args[i] == "--host" {
                if let Some(h) = args.get(i + 1) {
                    host = h.clone();
                }
            } else if args[i] == "--capsules-file" {
                if let Some(cf) = args.get(i + 1) {
                    capsules_file = Some(PathBuf::from(cf));
                }
            }
        }
        mcp_server::run_stdio(orch_home, host, capsules_file);
        return;
    }

    tauri::Builder::default()
        .manage(AppState {
            accounts: Mutex::new(HashMap::new()),
            pending_oauth_token: Mutex::new(None),
            allow_close: AtomicBool::new(false),
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                let state = window.state::<AppState>();
                if !state.allow_close.load(Ordering::SeqCst) {
                    let any_mounted = hosts::discover_hosts().iter().any(|h| h.mounted);
                    if any_mounted {
                        api.prevent_close();
                        let _ = window.emit("close-requested-while-mounted", ());
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_status,
            check_mcp_approval,
            github_device_start,
            github_device_poll,
            github_discover_repos,
            github_create_repo,
            mount_capsules,
            append_capsules_oauth,
            append_capsules_manual,
            switch_default_capsule,
            rename_capsule_skill,
            unmount_single_capsule,
            logout_account,
            enable_host,
            disable_host,
            sync_host_skills_cmd,
            restart_single_host,
            mark_host_restarted_cmd,
            get_capsule_orchestration,
            save_capsule_orchestration,
            get_orchestration_preset,
            set_onboarded,
            check_repo,
            mount_guest,
            list_habits,
            delete_habit,
            toggle_sub_harness,
            launch_harness_auth,
            copy_text,
            copy_guest_prompt,
            open_guest_folder,
            open_url,
            api_vault_status,
            api_vault_unlock,
            api_vault_upsert,
            api_vault_toggle,
            api_vault_delete,
            api_vault_test,
            force_close_window,
            leave_guest
        ])
        .run(tauri::generate_context!())
        .expect("error while running OrchRoam application");
}
