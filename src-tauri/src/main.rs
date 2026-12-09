#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod api_vault;
mod github_api;
mod harnesses;
mod hosts;
mod mcp_server;
mod memory_store;
mod roam_ops;

use api_vault::{ApiModelEntry, ApiModelPublic};
use github_api::{DeviceFlowPoll, DeviceFlowStart, DiscoveredRepo};
use memory_store::ActiveHabit;
use roam_ops::{ActionResult, AppStatus};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;
use tauri::{Emitter, Manager, State, WindowEvent};

struct AppState {
    token: Mutex<Option<String>>,
    allow_close: AtomicBool,
}

#[tauri::command]
async fn get_status(state: State<'_, AppState>) -> Result<AppStatus, String> {
    let has_tok = state.token.lock().map(|g| g.is_some()).unwrap_or(false);
    tauri::async_runtime::spawn_blocking(move || roam_ops::collect_status(has_tok))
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
async fn github_device_start() -> Result<DeviceFlowStart, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let start = github_api::start_device_flow()?;
        let _ = roam_ops::copy_text(&start.user_code);
        let _ = roam_ops::open_external_url(&start.verification_uri);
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
        if let Ok(mut guard) = state.token.lock() {
            *guard = Some(tok.clone());
        }
    }
    Ok(poll)
}

#[tauri::command]
async fn github_discover_repos(state: State<'_, AppState>) -> Result<GitHubReposResp, String> {
    let tok = state
        .token
        .lock()
        .ok()
        .and_then(|g| g.clone())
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
        .token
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
        .token
        .lock()
        .ok()
        .and_then(|g| g.clone())
        .ok_or_else(|| "缺少内存 GitHub 授权 Token，请重新登录".to_string())?;
    let user = github_user.unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        roam_ops::mount_capsules(&repo_urls, &tok, &selected_hosts, &user)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn switch_default_capsule(slug: String) -> Result<ActionResult, String> {
    tauri::async_runtime::spawn_blocking(move || roam_ops::switch_default_capsule(&slug))
        .await
        .map_err(|e| e.to_string())?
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
async fn mount_guest(
    repo_url: String,
    token: String,
    selected_hosts: Option<Vec<String>>,
    state: State<'_, AppState>,
) -> Result<ActionResult, String> {
    let list = selected_hosts.unwrap_or_else(|| vec!["workbuddy".to_string()]);
    let tok_clone = token.clone();
    let res = tauri::async_runtime::spawn_blocking(move || {
        roam_ops::mount_guest(&repo_url, &tok_clone, &list)
    })
    .await
    .map_err(|e| e.to_string())??;
    if let Ok(mut guard) = state.token.lock() {
        *guard = Some(token);
    }
    Ok(res)
}

#[tauri::command]
fn complete_login() -> Result<(), String> {
    roam_ops::complete_login()
}

#[tauri::command]
async fn cancel_login(state: State<'_, AppState>) -> Result<ActionResult, String> {
    let res = tauri::async_runtime::spawn_blocking(|| {
        roam_ops::leave_guest(false, false, "keep", None)
    })
    .await
    .map_err(|e| e.to_string())??;
    if let Ok(mut guard) = state.token.lock() {
        *guard = None;
    }
    Ok(res)
}

#[tauri::command]
fn list_habits() -> Result<Vec<ActiveHabit>, String> {
    let orch_dir = roam_ops::get_mounted_orch_dir(&roam_ops::mcp_json_path())
        .unwrap_or_else(roam_ops::default_guest_dir);
    memory_store::list_active_habits(&orch_dir)
}

#[tauri::command]
fn delete_habit(target: String) -> Result<String, String> {
    let orch_dir = roam_ops::get_mounted_orch_dir(&roam_ops::mcp_json_path())
        .unwrap_or_else(roam_ops::default_guest_dir);
    let ev = memory_store::delete_habit(&orch_dir, &target, "用户在 OrchRoam 界面撤销", "orch-roam-ui")?;
    Ok(format!("已撤销习惯：{}", ev.text))
}

#[tauri::command]
fn toggle_sub_harness(harness_id: String, enabled: bool) -> Result<String, String> {
    harnesses::set_harness_enabled(&harness_id, enabled)?;
    Ok(format!(
        "已{}子 Harness：{}",
        if enabled { "启用" } else { "停用" },
        harness_id
    ))
}

#[tauri::command]
fn launch_harness_auth(harness_id: String, switch_account: bool) -> Result<String, String> {
    harnesses::launch_harness_auth(&harness_id, switch_account)
}

#[tauri::command]
async fn restart_workbuddy() -> Result<ActionResult, String> {
    tauri::async_runtime::spawn_blocking(|| {
        let mounted: Vec<String> = hosts::discover_hosts()
            .into_iter()
            .filter(|h| h.mounted)
            .map(|h| h.id)
            .collect();
        let restarted = hosts::restart_hosts(&mounted);
        if restarted.is_empty() {
            return roam_ops::restart_workbuddy();
        }
        Ok(ActionResult {
            ok: true,
            message: format!("已重启已挂载主控：{}", restarted.join(", ")),
            detail: restarted.join(","),
        })
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
fn copy_text(text: String) -> Result<(), String> {
    roam_ops::copy_text(&text)
}

#[tauri::command]
fn copy_guest_prompt() -> Result<String, String> {
    let orch_dir = roam_ops::get_mounted_orch_dir(&roam_ops::mcp_json_path())
        .unwrap_or_else(roam_ops::default_guest_dir);
    roam_ops::copy_guest_prompt(&orch_dir)
}

#[tauri::command]
fn open_guest_folder() -> Result<ActionResult, String> {
    let orch_dir = roam_ops::get_mounted_orch_dir(&roam_ops::mcp_json_path())
        .unwrap_or_else(roam_ops::default_guest_dir);
    roam_ops::open_guest_folder(&orch_dir)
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
        Ok(format!("✅ 连通成功！返回：{}", reply.chars().take(80).collect::<String>()))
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
    let stored = state.token.lock().ok().and_then(|g| g.clone());
    let effective = token_override
        .filter(|s| !s.trim().is_empty())
        .or(stored);
    let res = tauri::async_runtime::spawn_blocking(move || {
        roam_ops::leave_guest(
            push_to_cloud,
            keep_mcp_and_skill,
            &clean_chat_mode,
            effective.as_deref(),
        )
    })
    .await
    .map_err(|e| e.to_string())??;
    if let Ok(mut guard) = state.token.lock() {
        *guard = None;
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
            token: Mutex::new(None),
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
            switch_default_capsule,
            set_onboarded,
            check_repo,
            mount_guest,
            complete_login,
            cancel_login,
            list_habits,
            delete_habit,
            toggle_sub_harness,
            launch_harness_auth,
            restart_workbuddy,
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
