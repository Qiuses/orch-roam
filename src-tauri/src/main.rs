#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api_vault;
mod chat_capture;
mod device_login;
mod extensions;
mod github_api;
mod harnesses;
mod hosts;
mod jobs;
mod mcp_server;
mod memory_store;
mod memory_merge;
mod git_merge;
mod orchestration;
mod roam_ops;
mod sessions;
mod sync_guard;

use api_vault::{ApiModelEntry, ApiModelPublic};
use extensions::{ExtensionsSnapshot, McpExtItem, PluginExtItem, PromptExtItem};
use github_api::{DeviceFlowPoll, DeviceFlowStart, DiscoveredRepo};
use jobs::{JobRecord, JobsBoardSnapshot};
use memory_store::ActiveHabit;
use orchestration::OrchestrationConfig;
use roam_ops::{AccountView, ActionResult, AppStatus, AppendCapsulesResult};
use sessions::{SessionItem, SyncSessionsResult};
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

fn capsule_dir_for_slug(slug: Option<&str>) -> Result<PathBuf, String> {
    let reg = roam_ops::read_capsules_registry(&roam_ops::capsules_file_path())
        .ok_or("未找到挂载记录，请刷新后重新选择仓库")?;
    let key = slug.map(str::trim).filter(|x| !x.is_empty()).unwrap_or(&reg.default_slug);
    reg.capsules.iter().find(|c| c.slug == key)
        .map(|c| PathBuf::from(&c.dir)).filter(|dir| dir.is_dir())
        .ok_or_else(|| format!("仓库 {key} 已不可用，请刷新并重新选择"))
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
    hosts::is_workbuddy_mcp_approved()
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
async fn github_discover_repos(
    include_other: Option<bool>,
    state: State<'_, AppState>,
) -> Result<GitHubReposResp, String> {
    let tok = state
        .pending_oauth_token
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .ok_or_else(|| "尚未完成 GitHub 授权，请先点击 GitHub 登录".to_string())?;
    let (username, repos) =
        tauri::async_runtime::spawn_blocking(move || github_api::list_user_repos(&tok, include_other.unwrap_or(false)))
            .await
            .map_err(|e| e.to_string())??;
    Ok(GitHubReposResp { username, repos })
}

fn selected_account(accounts: &Mutex<HashMap<String, AccountAuth>>, id: &str) -> Result<AccountAuth, String> {
    accounts.lock().map_err(|_| "账号状态不可用")?.get(id).cloned()
        .ok_or_else(|| "所选账号的授权已失效。请使用「添加账号」重新授权，无需退出当前工作区。".into())
}

#[tauri::command]
async fn workspace_repos(account_id: String, state: State<'_, AppState>) -> Result<Vec<DiscoveredRepo>, String> {
    let acc = selected_account(&state.accounts, &account_id)?;
    tauri::async_runtime::spawn_blocking(move || {
        let (owner, repos) = github_api::list_user_repos(&acc.token, true)?;
        if !owner.eq_ignore_ascii_case(&acc.username) {
            return Err("该凭据的所有者与仓库账号不同，请使用项目所属账号授权。".into());
        }
        Ok(repos.into_iter().filter(|r| github_api::owned_repo_url(&owner, &r.full_name).is_ok()).collect())
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn attach_workspace(
    account_id: String,
    full_name: String,
    alias_overrides: Option<HashMap<String, String>>,
    existing_renames: Option<HashMap<String, String>>,
    state: State<'_, AppState>,
) -> Result<AppendCapsulesResult, String> {
    let acc = selected_account(&state.accounts, &account_id)?;
    let url = github_api::owned_repo_url(&acc.username, &full_name)?;
    tauri::async_runtime::spawn_blocking(move || {
        roam_ops::append_capsules(
            &[url], &acc.token, &acc.username, &acc.id,
            &alias_overrides.unwrap_or_default(), &existing_renames.unwrap_or_default(), true,
        )
    }).await.map_err(|e| e.to_string())?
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
        .ok_or_else(|| "缺少新账号的 GitHub 授权 Token，请先完成授权".to_string())?;
    let user = github_user.unwrap_or_else(|| "github".to_string());
    let acc_id = format!("oauth:{}", user.to_lowercase());
    let tok_clone = tok.clone();
    let user_clone = user.clone();
    let acc_id_clone = acc_id.clone();
    let ov = alias_overrides.unwrap_or_default();
    let er = existing_renames.unwrap_or_default();

    let res = tauri::async_runtime::spawn_blocking(move || {
        roam_ops::append_capsules(&repo_urls, &tok_clone, &user_clone, &acc_id_clone, &ov, &er, false)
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
        roam_ops::append_capsules(&[repo_url], &tok_clone, &owner_clone, &acc_id_clone, &ov, &er, false)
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
async fn toggle_capsule_in_all(slug: String, enabled: bool) -> Result<ActionResult, String> {
    tauri::async_runtime::spawn_blocking(move || roam_ops::toggle_capsule_in_all(&slug, enabled))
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
            .map(|a| a.token.clone())
    });
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = device_login::lock()?;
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
        let _guard = device_login::lock()?;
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
fn get_capsule_orchestration(capsule_slug: Option<String>) -> Result<OrchestrationConfig, String> {
    let dir = capsule_dir_for_slug(capsule_slug.as_deref())?;
    Ok(orchestration::load_orchestration(&dir))
}

#[tauri::command]
fn save_capsule_orchestration(
    capsule_slug: Option<String>,
    config: OrchestrationConfig,
) -> Result<String, String> {
    let dir = capsule_dir_for_slug(capsule_slug.as_deref())?;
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
    if capsule_slug.as_deref() == Some("__all__") {
        let mut all = Vec::new();
        if let Some(reg) = roam_ops::read_capsules_registry(&roam_ops::capsules_file_path()) {
            for c in reg.capsules {
                if let Ok(mut list) = memory_store::list_active_habits(std::path::Path::new(&c.dir)) {
                    for h in &mut list {
                        h.category = format!("{} · {}", c.repo_name, h.category);
                    }
                    all.extend(list);
                }
            }
        }
        return Ok(all);
    }
    let dir = capsule_dir_for_slug(capsule_slug.as_deref())?;
    memory_store::list_active_habits(&dir)
}

#[tauri::command]
fn delete_habit(target: String, capsule_slug: Option<String>) -> Result<String, String> {
    let dir = capsule_dir_for_slug(capsule_slug.as_deref())?;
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
fn open_recovery_folder() -> Result<ActionResult, String> {
    roam_ops::open_guest_folder(&roam_ops::default_guest_dir())
}

#[tauri::command]
fn open_guest_folder(capsule_slug: Option<String>) -> Result<ActionResult, String> {
    let dir = capsule_dir_for_slug(capsule_slug.as_deref())?;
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
async fn api_vault_fetch_models(
    base_url: String,
    api_key: String,
    protocol: String,
) -> Result<Vec<String>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        api_vault::fetch_remote_models(&base_url, &api_key, &protocol)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn api_vault_ping(
    base_url: String,
    api_key: String,
    protocol: String,
) -> Result<u64, String> {
    tauri::async_runtime::spawn_blocking(move || {
        api_vault::ping_endpoint(&base_url, &api_key, &protocol)
    })
    .await
    .map_err(|e| e.to_string())?
}

// ==================== ASYNC JOBS & SWARM BOARD ====================
#[tauri::command]
async fn jobs_snapshot() -> Result<JobsBoardSnapshot, String> {
    tauri::async_runtime::spawn_blocking(jobs::snapshot_board)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn jobs_cancel(job_id: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || jobs::cancel_job(&job_id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn jobs_retry(
    job_id: String,
    new_target: String,
    new_model: Option<String>,
) -> Result<JobRecord, String> {
    tauri::async_runtime::spawn_blocking(move || {
        jobs::retry_job_with_target(
            active_orch_dir(),
            "orch-roam-ui".to_string(),
            &job_id,
            new_target,
            new_model,
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn create_capsule_in_app(
    account_id: Option<String>,
    repo_name: String,
    role: String,
    template: String,
    skill_alias: Option<String>,
    state: State<'_, AppState>,
) -> Result<ActionResult, String> {
    let acc = {
        let guard = state.accounts.lock().map_err(|_| "状态锁失败".to_string())?;
        if let Some(ref aid) = account_id {
            guard.get(aid).cloned()
        } else {
            guard.values().next().cloned()
        }
    }
    .ok_or_else(|| "当前内存中没有已登录的 GitHub 账号凭据，请先通过「添加账号」重新授权".to_string())?;

    let clean_name = repo_name.trim().to_string();
    if clean_name.is_empty() {
        return Err("仓库名称不能为空".to_string());
    }
    let eff_role = if role == "workspace" { "workspace" } else { "core" }.to_string();
    let eff_tpl = if eff_role == "core" { "core".to_string() } else { template };
    let alias_override = skill_alias
        .map(|s| orchestration::sanitize_alias(&s))
        .filter(|s| !s.is_empty());

    tauri::async_runtime::spawn_blocking(move || {
        // 1. Create private repo on GitHub from template
        let created = github_api::create_capsule_from_template(&acc.token, &clean_name)?;
        // Brief wait so GitHub finishes populating template branch before clone
        std::thread::sleep(std::time::Duration::from_millis(1800));

        // 2. Append/mount into local guest workspace
        let mut overrides = HashMap::new();
        if let Some(ref al) = alias_override {
            overrides.insert(created.clone_url.clone(), al.clone());
        }
        let app_res = roam_ops::append_capsules(
            &[created.clone_url.clone()],
            &acc.token,
            &acc.username,
            &acc.id,
            &overrides,
            &HashMap::new(),
            false,
        )?;
        if !app_res.ok {
            return Err(app_res.message);
        }

        // 3. Scaffold selected practical template files into the mounted capsule
        if let Some(reg) = roam_ops::read_capsules_registry(&roam_ops::capsules_file_path()) {
            if let Some(cap) = reg.capsules.iter().find(|c| c.repo_url == created.clone_url) {
                let cap_dir = PathBuf::from(&cap.dir);
                let _ = orchestration::scaffold_capsule_files(
                    &cap_dir,
                    &eff_role,
                    &eff_tpl,
                    &cap.repo_name,
                    &cap.skill_alias,
                );
                let _ = memory_store::build_memory_tree(&cap_dir, &cap.slug, &cap.repo_name);
                // Sync skills across mounted hosts immediately
                let tuples: Vec<(String, String, String, PathBuf)> = reg
                    .capsules
                    .iter()
                    .filter(|c| {
                        if c.slug == reg.default_slug {
                            return true;
                        }
                        let (r, _) = orchestration::detect_capsule_role(std::path::Path::new(&c.dir));
                        r == "workspace" && c.enabled_in_all
                    })
                    .map(|c| (c.slug.clone(), c.skill.clone(), c.repo_name.clone(), PathBuf::from(&c.dir)))
                    .collect();
                for h in hosts::discover_hosts().into_iter().filter(|x| x.mounted) {
                    let _ = hosts::sync_host_skills(&h.id, &reg.default_slug, &tuples);
                }
            }
        }

        Ok(ActionResult {
            ok: true,
            message: format!(
                "已创建私有仓库 {} 并按「{}」模板初始化且自动挂载！",
                created.full_name, eff_tpl
            ),
            detail: created.full_name,
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

// ==================== v5.2 WHITE-BOX MEMORY CENTER & DOCTOR ====================
#[tauri::command]
fn mem_list_procedures(capsule_slug: Option<String>) -> Result<Vec<memory_store::ProcedureItem>, String> {
    Ok(memory_store::list_procedures(&capsule_dir_for_slug(capsule_slug.as_deref())?))
}

#[tauri::command]
fn mem_upsert_procedure(
    capsule_slug: Option<String>,
    item: memory_store::ProcedureItem,
) -> Result<memory_store::ProcedureItem, String> {
    memory_store::upsert_procedure(&capsule_dir_for_slug(capsule_slug.as_deref())?, item)
}

#[tauri::command]
fn mem_archive_procedure(capsule_slug: Option<String>, id: String, archived: bool) -> Result<String, String> {
    memory_store::archive_procedure(&capsule_dir_for_slug(capsule_slug.as_deref())?, &id, archived)?;
    Ok(if archived { "已归档过程记忆" } else { "已恢复过程记忆" }.to_string())
}

#[tauri::command]
fn mem_delete_procedure(capsule_slug: Option<String>, id: String) -> Result<String, String> {
    memory_store::delete_procedure(&capsule_dir_for_slug(capsule_slug.as_deref())?, &id)?;
    Ok("已删除过程记忆".to_string())
}

#[tauri::command]
fn mem_list_decisions(capsule_slug: Option<String>) -> Result<Vec<memory_store::DecisionItem>, String> {
    Ok(memory_store::list_decisions(&capsule_dir_for_slug(capsule_slug.as_deref())?))
}

#[tauri::command]
fn mem_log_decision(
    capsule_slug: Option<String>,
    decision: String,
    reason: String,
    rejected: Vec<String>,
) -> Result<memory_store::DecisionItem, String> {
    memory_store::log_decision_rich(
        &capsule_dir_for_slug(capsule_slug.as_deref())?,
        &decision,
        &reason,
        rejected,
        "orch-roam-ui",
    )
}

#[tauri::command]
fn mem_archive_decision(capsule_slug: Option<String>, id: String, archived: bool) -> Result<String, String> {
    memory_store::archive_decision(&capsule_dir_for_slug(capsule_slug.as_deref())?, &id, archived)?;
    Ok(if archived { "已归档决策" } else { "已恢复决策" }.to_string())
}

#[tauri::command]
fn mem_delete_decision(capsule_slug: Option<String>, id: String) -> Result<String, String> {
    memory_store::delete_decision(&capsule_dir_for_slug(capsule_slug.as_deref())?, &id)?;
    Ok("已删除决策".to_string())
}

#[tauri::command]
fn mem_read_pitfalls(capsule_slug: Option<String>) -> Result<String, String> {
    Ok(memory_store::read_pitfalls(&capsule_dir_for_slug(capsule_slug.as_deref())?))
}

#[tauri::command]
fn mem_save_pitfalls(capsule_slug: Option<String>, content: String) -> Result<String, String> {
    memory_store::save_pitfalls(&capsule_dir_for_slug(capsule_slug.as_deref())?, &content)?;
    Ok("已保存项目踩坑录".to_string())
}

#[tauri::command]
fn mem_list_evolutions(capsule_slug: Option<String>) -> Result<Vec<memory_store::EvolutionProposal>, String> {
    Ok(memory_store::list_evolution_proposals(&capsule_dir_for_slug(capsule_slug.as_deref())?))
}

#[tauri::command]
fn mem_accept_evolution(capsule_slug: Option<String>, id: String) -> Result<String, String> {
    let ws_dir = capsule_dir_for_slug(capsule_slug.as_deref())?;
    let core_dir = active_orch_dir();
    memory_store::accept_evolution_proposal(&ws_dir, &core_dir, &ws_dir, &id)
}

#[tauri::command]
fn mem_reject_evolution(capsule_slug: Option<String>, id: String) -> Result<String, String> {
    memory_store::reject_evolution_proposal(&capsule_dir_for_slug(capsule_slug.as_deref())?, &id)
}

#[tauri::command]
async fn sessions_distill_evolution(
    capsule_slug: Option<String>,
    scope: String,
    file_path: String,
    title: String,
    api_model_id: Option<String>,
) -> Result<String, String> {
    let target_dir = capsule_dir_for_slug(capsule_slug.as_deref())?;
    let core_dir = active_orch_dir();
    tauri::async_runtime::spawn_blocking(move || {
        let preview = sessions::preview_session(&scope, &file_path)?;
        let snippet: String = preview.chars().take(6000).collect();

        // Try unlocked API sub-model if available; otherwise create a clean structured draft proposal
        let mut created_count = 0usize;
        if let Some(pass) = api_vault::load_ephemeral_passphrase() {
            if let Ok(models) = api_vault::load_vault(&core_dir, &pass) {
                let chosen = api_model_id
                    .as_deref()
                    .and_then(|id| models.iter().find(|m| m.id == id && m.enabled))
                    .or_else(|| models.iter().find(|m| m.enabled));
                if let Some(model) = chosen {
                    let sys = "你是个人 Agent 记忆蒸馏器。请从下面这段对话摘录中，提炼 1~2 条最有复用价值的「过程记忆 / 被否决方案 / 个人习惯」，严格输出 JSON 数组，每项含字段：scope(\"core\"或\"workspace\")、kind(\"procedure\"|\"decision\"|\"pitfall\"|\"habit\")、title、content、trigger、steps(字符串数组)、verify、rejected(字符串数组)。不要输出多余解释。";
                    let prompt = format!("会话标题：{}\n\n对话摘录：\n{}", title, snippet);
                    if let Ok(resp) = api_vault::call_openai_compatible(model, &prompt, Some(sys)) {
                        let json_slice = if let (Some(a), Some(b)) = (resp.find('['), resp.rfind(']')) {
                            &resp[a..=b]
                        } else {
                            resp.as_str()
                        };
                        if let Ok(arr) = serde_json::from_str::<Vec<memory_store::EvolutionProposal>>(json_slice) {
                            for mut p in arr {
                                p.evidence = format!("会话蒸馏：{}", title);
                                p.status = "pending".to_string();
                                if memory_store::add_evolution_proposal(&target_dir, p).is_ok() {
                                    created_count += 1;
                                }
                            }
                        }
                    }
                }
            }
        }

        if created_count == 0 {
            let draft = memory_store::EvolutionProposal {
                id: String::new(),
                created_at: String::new(),
                scope: "workspace".to_string(),
                kind: "procedure".to_string(),
                title: format!("复盘：{}", title.chars().take(40).collect::<String>()),
                content: snippet.chars().take(260).collect(),
                trigger: title.clone(),
                steps: vec!["请在「记忆中心 → 进化建议」完善关键步骤后点采纳".to_string()],
                verify: String::new(),
                rejected: vec![],
                evidence: format!("会话摘要导入：{}", title),
                status: "pending".to_string(),
            };
            memory_store::add_evolution_proposal(&target_dir, draft)?;
            return Ok("未检测到已解锁的 API 模型，已将本次会话摘要生成 1 条待审进化草稿至「记忆中心 → 进化建议」".to_string());
        }
        Ok(format!(
            "已通过 API 模型从会话「{}」提炼出 {} 条进化建议，请前往「记忆中心 → 进化建议」一键采纳！",
            title, created_count
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn doctor_run() -> Result<Vec<roam_ops::DoctorCheckItem>, String> {
    tauri::async_runtime::spawn_blocking(roam_ops::run_environment_doctor)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn doctor_fix(action: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || roam_ops::fix_doctor_issue(&action))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn jobs_clear_finished() -> usize {
    jobs::clear_finished_jobs()
}

// ==================== CAPSULE ROLE & DOC EDITOR ====================
#[tauri::command]
fn set_capsule_role(
    slug: String,
    role: String,
    template: Option<String>,
) -> Result<ActionResult, String> {
    roam_ops::set_capsule_role(&slug, &role, template.as_deref())
}

#[tauri::command]
fn list_capsule_docs(slug: String) -> Result<Vec<orchestration::CapsuleDocItem>, String> {
    let dir = capsule_dir_for_slug(Some(&slug))?;
    let (role, tpl) = orchestration::detect_capsule_role(&dir);
    Ok(orchestration::list_capsule_docs(&dir, &role, &tpl))
}

#[tauri::command]
fn save_capsule_doc(slug: String, rel_path: String, content: String) -> Result<String, String> {
    let dir = capsule_dir_for_slug(Some(&slug))?;
    orchestration::save_capsule_doc(&dir, &rel_path, &content)?;
    Ok(format!("已保存 {}", rel_path))
}

#[tauri::command]
fn ext_toggle_any_skill_host(
    capsule_slug: Option<String>,
    name: String,
    host_id: String,
    enabled: bool,
) -> Result<String, String> {
    extensions::toggle_any_skill_host(&capsule_dir_for_slug(capsule_slug.as_deref())?, &name, &host_id, enabled)
}

#[tauri::command]
fn ext_toggle_any_mcp_host(
    capsule_slug: Option<String>,
    name: String,
    host_id: String,
    enabled: bool,
) -> Result<String, String> {
    extensions::toggle_any_mcp_host(&capsule_dir_for_slug(capsule_slug.as_deref())?, &name, &host_id, enabled)
}

#[tauri::command]
fn ext_save_local_prompt(host_id: String, content: String) -> Result<String, String> {
    extensions::save_local_prompt_file(&host_id, &content)
}

// ==================== EXTENSIONS CENTER (CLOUD / LOCAL) ====================
#[tauri::command]
async fn extensions_list(capsule_slug: Option<String>) -> Result<ExtensionsSnapshot, String> {
    let dir = capsule_dir_for_slug(capsule_slug.as_deref())?;
    tauri::async_runtime::spawn_blocking(move || extensions::list_extensions(&dir))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
fn ext_save_skill(capsule_slug: Option<String>, name: String, content: String) -> Result<String, String> {
    extensions::save_cloud_skill(&capsule_dir_for_slug(capsule_slug.as_deref())?, &name, &content)
}

#[tauri::command]
fn ext_import_skill(capsule_slug: Option<String>, host_id: String, name: String) -> Result<String, String> {
    extensions::import_local_skill_to_cloud(&capsule_dir_for_slug(capsule_slug.as_deref())?, &host_id, &name)
}

#[tauri::command]
fn ext_toggle_skill_host(
    capsule_slug: Option<String>,
    name: String,
    host_id: String,
    enabled: bool,
) -> Result<String, String> {
    extensions::toggle_cloud_skill_host(&capsule_dir_for_slug(capsule_slug.as_deref())?, &name, &host_id, enabled)
}

#[tauri::command]
fn ext_delete_skill(capsule_slug: Option<String>, name: String) -> Result<String, String> {
    extensions::delete_cloud_skill(&capsule_dir_for_slug(capsule_slug.as_deref())?, &name)
}

#[tauri::command]
fn ext_save_mcp(capsule_slug: Option<String>, entry: McpExtItem) -> Result<String, String> {
    extensions::save_cloud_mcp(&capsule_dir_for_slug(capsule_slug.as_deref())?, entry)
}

#[tauri::command]
fn ext_import_mcp(capsule_slug: Option<String>, host_id: String, name: String) -> Result<String, String> {
    extensions::import_local_mcp_to_cloud(&capsule_dir_for_slug(capsule_slug.as_deref())?, &host_id, &name)
}

#[tauri::command]
fn ext_toggle_mcp_host(
    capsule_slug: Option<String>,
    name: String,
    host_id: String,
    enabled: bool,
) -> Result<String, String> {
    extensions::toggle_cloud_mcp_host(&capsule_dir_for_slug(capsule_slug.as_deref())?, &name, &host_id, enabled)
}

#[tauri::command]
fn ext_delete_mcp(capsule_slug: Option<String>, name: String) -> Result<String, String> {
    extensions::delete_cloud_mcp(&capsule_dir_for_slug(capsule_slug.as_deref())?, &name)
}

#[tauri::command]
fn ext_save_prompt(capsule_slug: Option<String>, entry: PromptExtItem) -> Result<String, String> {
    extensions::save_cloud_prompt(&capsule_dir_for_slug(capsule_slug.as_deref())?, entry)
}

#[tauri::command]
fn ext_toggle_prompt(capsule_slug: Option<String>, id: String, enabled: bool) -> Result<String, String> {
    extensions::toggle_cloud_prompt(&capsule_dir_for_slug(capsule_slug.as_deref())?, &id, enabled)
}

#[tauri::command]
fn ext_delete_prompt(capsule_slug: Option<String>, id: String) -> Result<String, String> {
    extensions::delete_cloud_prompt(&capsule_dir_for_slug(capsule_slug.as_deref())?, &id)
}

#[tauri::command]
fn ext_save_plugin(capsule_slug: Option<String>, entry: PluginExtItem) -> Result<String, String> {
    extensions::save_cloud_plugin(&capsule_dir_for_slug(capsule_slug.as_deref())?, entry)
}

#[tauri::command]
fn ext_delete_plugin(capsule_slug: Option<String>, id: String) -> Result<String, String> {
    extensions::delete_cloud_plugin(&capsule_dir_for_slug(capsule_slug.as_deref())?, &id)
}

#[tauri::command]
async fn ext_install_plugin(install_cmd: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || extensions::run_plugin_install_cmd(&install_cmd))
        .await
        .map_err(|e| e.to_string())?
}

// ==================== SESSIONS HISTORY (BIDIRECTIONAL GZIP) ====================
#[tauri::command]
async fn synchronize_repository(
    slug: String,
    direction: sync_guard::Direction,
    expected_dialogue: Option<String>,
    token_override: Option<String>,
    state: State<'_, AppState>,
) -> Result<sync_guard::Receipt, String> {
    let cap = roam_ops::read_capsules_registry(&roam_ops::capsules_file_path())
        .and_then(|r| r.capsules.into_iter().find(|c| c.slug == slug))
        .ok_or("仓库未挂载，请刷新工作台。")?;
    let token = token_override.filter(|t| !t.trim().is_empty())
        .or_else(|| selected_account(&state.accounts, &cap.account_id).ok().map(|a| a.token))
        .ok_or("此仓库尚未授权。请恢复所属账号的登录，或仅为本次同步填写 Token。")?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = device_login::lock()?;
        let dir = capsule_dir_for_slug(Some(&slug))?;
        let current = roam_ops::read_capsules_registry(&roam_ops::capsules_file_path())
            .and_then(|r| r.capsules.into_iter().find(|c| c.slug == slug)).ok_or("仓库已卸载")?;
        if current.account_id != cap.account_id || current.repo_name != cap.repo_name ||
            current.dir != cap.dir || dir.is_symlink() || dir.parent() != Some(roam_ops::default_guest_dir().as_path()) {
            return Err("仓库状态已改变，请重新选择。".into());
        }
        let owner = cap.repo_name.split('/').next().unwrap_or("");
        let expected = github_api::owned_repo_url(owner, &cap.repo_name)?;
        if let Some(rel) = expected_dialogue.as_deref() {
            chat_capture::validate_path(rel)?;
            if direction == sync_guard::Direction::Download {
                return Err("拉取不会上传本机归档。".into());
            }
        }
        let mut receipt = if dir.join(".git").is_dir() {
            for args in [vec!["remote","get-url","--all","origin"], vec!["remote","get-url","--push","--all","origin"]] {
                let remote = sync_guard::git(&dir, &args)?;
                if !remote.trim().trim_end_matches(".git").eq_ignore_ascii_case(expected.trim_end_matches(".git")) {
                    return Err("Git 远端地址与已挂载的 GitHub 仓库不一致，未执行同步。".into());
                }
            }
            sync_guard::synchronize_git(&dir, token.trim(), direction)
        } else {
            github_api::synchronize_api(&dir, &cap.repo_name, token.trim(), direction)
        }?;
        if let Some(rel) = expected_dialogue {
            chat_capture::verify_archive(&dir, &rel, &receipt.revision, token.trim())
                .map_err(|e| format!("仓库已同步，但未能确认指定对话。{e}"))?;
            receipt.message.push_str(&format!(" 已核对该提交中的聊天正文 {rel}。"));
        }
        Ok(receipt)
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn import_dialogue(slug: String, content: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = device_login::lock()?;
        let dir = capsule_dir_for_slug(Some(&slug))?;
        sessions::import_dialogue(&dir, &content)
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
async fn sessions_list_local(host_filter: Option<String>) -> Result<Vec<SessionItem>, String> {
    tauri::async_runtime::spawn_blocking(move || sessions::list_local_sessions(host_filter.as_deref()))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn sessions_list_cloud(capsule_slug: Option<String>) -> Result<Vec<SessionItem>, String> {
    let dir = capsule_dir_for_slug(capsule_slug.as_deref())?;
    tauri::async_runtime::spawn_blocking(move || sessions::list_cloud_sessions(&dir))
        .await
        .map_err(|e| e.to_string())?
}

#[derive(serde::Deserialize)]
struct SyncSessionTarget {
    id: String,
    host: String,
    file_path: String,
    project_name: String,
}

#[tauri::command]
async fn sessions_sync_to_cloud(
    capsule_slug: Option<String>,
    targets: Vec<SyncSessionTarget>,
    smart_slim: bool,
    delete_local: bool,
) -> Result<SyncSessionsResult, String> {
    let dir = capsule_dir_for_slug(capsule_slug.as_deref())?;
    let tuples: Vec<(String, String, String, String)> = targets
        .into_iter()
        .map(|t| (t.id, t.host, t.file_path, t.project_name))
        .collect();
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = device_login::lock()?;
        if !dir.is_dir() { return Err("工作区已不可用，未归档。".into()); }
        sessions::sync_sessions_to_cloud(&dir, &tuples, smart_slim, delete_local)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn sessions_restore_to_local(
    capsule_slug: Option<String>,
    host: String,
    id: String,
) -> Result<String, String> {
    let dir = capsule_dir_for_slug(capsule_slug.as_deref())?;
    tauri::async_runtime::spawn_blocking(move || sessions::restore_cloud_session_to_local(&dir, &host, &id))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn sessions_preview(scope: String, file_path: String) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || sessions::preview_session(&scope, &file_path))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
fn sessions_delete_local(host: String, file_path: String) -> Result<String, String> {
    sessions::delete_local_session(&host, &file_path)
}

#[tauri::command]
fn sessions_delete_cloud(capsule_slug: Option<String>, host: String, id: String) -> Result<String, String> {
    sessions::delete_cloud_session(&capsule_dir_for_slug(capsule_slug.as_deref())?, &host, &id)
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
    account_tokens: Option<HashMap<String, String>>,
    state: State<'_, AppState>,
) -> Result<ActionResult, String> {
    let mut tok_map: HashMap<String, String> = HashMap::new();
    if let Ok(guard) = state.accounts.lock() {
        for (k, v) in guard.iter() {
            tok_map.insert(k.clone(), v.token.clone());
        }
    }
    for (id, token) in account_tokens.unwrap_or_default() {
        if !id.is_empty() && !token.trim().is_empty() {
            tok_map.insert(id, token);
        }
    }
    let fallback = token_override.filter(|s| !s.trim().is_empty());
    let res = tauri::async_runtime::spawn_blocking(move || {
        let _guard = device_login::lock()?;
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
    if args.get(1).is_some_and(|a| a == "--orch-chat-event") {
        chat_capture::handle_event();
        return;
    }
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

    roam_ops::migrate_guest();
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
                    let any_mounted = roam_ops::capsules_file_path().is_file();
                    if any_mounted {
                        api.prevent_close();
                        let _ = window.emit("close-requested-while-mounted", ());
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            get_status,
            device_login::resume_github,
            device_login::set_remembered,
            check_mcp_approval,
            github_device_start,
            github_device_poll,
            github_discover_repos,
            workspace_repos,
            attach_workspace,
            github_create_repo,
            mount_capsules,
            append_capsules_oauth,
            append_capsules_manual,
            switch_default_capsule,
            toggle_capsule_in_all,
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
            open_recovery_folder,
            open_url,
            api_vault_status,
            api_vault_unlock,
            api_vault_upsert,
            api_vault_toggle,
            api_vault_delete,
            api_vault_test,
            api_vault_fetch_models,
            api_vault_ping,
            jobs_snapshot,
            jobs_cancel,
            jobs_retry,
            jobs_clear_finished,
            extensions_list,
            ext_save_skill,
            ext_import_skill,
            ext_toggle_skill_host,
            ext_toggle_any_skill_host,
            ext_delete_skill,
            ext_save_mcp,
            ext_import_mcp,
            ext_toggle_mcp_host,
            ext_toggle_any_mcp_host,
            ext_delete_mcp,
            ext_save_prompt,
            ext_toggle_prompt,
            ext_delete_prompt,
            ext_save_local_prompt,
            ext_save_plugin,
            ext_delete_plugin,
            ext_install_plugin,
            set_capsule_role,
            list_capsule_docs,
            save_capsule_doc,
            create_capsule_in_app,
            mem_list_procedures,
            mem_upsert_procedure,
            mem_archive_procedure,
            mem_delete_procedure,
            mem_list_decisions,
            mem_log_decision,
            mem_archive_decision,
            mem_delete_decision,
            mem_read_pitfalls,
            mem_save_pitfalls,
            mem_list_evolutions,
            mem_accept_evolution,
            mem_reject_evolution,
            sessions_distill_evolution,
            doctor_run,
            doctor_fix,
            chat_capture::chat_inbox,
            chat_capture::chat_hook_example,
            synchronize_repository,
            import_dialogue,
            sessions_list_local,
            sessions_list_cloud,
            sessions_sync_to_cloud,
            sessions_restore_to_local,
            sessions_preview,
            sessions_delete_local,
            sessions_delete_cloud,
            force_close_window,
            leave_guest
        ])
        .run(tauri::generate_context!())
        .expect("error while running OrchRoam application");
}

#[cfg(test)]
mod workspace_tests {
    use super::*;

    #[test]
    fn workspace_selection_never_falls_back_to_another_account() {
        let accounts = Mutex::new(["alpha", "beta"].into_iter().map(|user| {
            let id = format!("oauth:{user}");
            (id.clone(), AccountAuth { id, username: user.into(), token: format!("test-{user}"), auth_type: "oauth".into() })
        }).collect());
        let selected = selected_account(&accounts, "oauth:beta").unwrap();
        assert_eq!(selected.token, "test-beta");
        assert!(selected_account(&accounts, "oauth:expired").is_err());
    }
}
