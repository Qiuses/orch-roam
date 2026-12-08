#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod mcp_server;
mod roam_ops;

use roam_ops::{ActionResult, AppStatus};
use std::path::PathBuf;
use std::sync::Mutex;
use tauri::State;

struct AppState {
    token: Mutex<Option<String>>,
}

#[tauri::command]
fn get_status(state: State<'_, AppState>) -> AppStatus {
    let has_tok = state.token.lock().map(|g| g.is_some()).unwrap_or(false);
    roam_ops::collect_status(has_tok)
}

#[tauri::command]
fn mount_guest(
    repo_url: String,
    token: String,
    state: State<'_, AppState>,
) -> Result<ActionResult, String> {
    let res = roam_ops::mount_guest(&repo_url, &token)?;
    if let Ok(mut guard) = state.token.lock() {
        *guard = Some(token);
    }
    Ok(res)
}

#[tauri::command]
fn restart_workbuddy() -> Result<ActionResult, String> {
    roam_ops::restart_workbuddy()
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

#[tauri::command]
fn leave_guest(
    push_to_cloud: bool,
    token_override: Option<String>,
    state: State<'_, AppState>,
) -> Result<ActionResult, String> {
    let stored = state.token.lock().ok().and_then(|g| g.clone());
    let effective = token_override
        .filter(|s| !s.trim().is_empty())
        .or(stored);
    let res = roam_ops::leave_guest(push_to_cloud, effective.as_deref())?;
    if let Ok(mut guard) = state.token.lock() {
        *guard = None;
    }
    Ok(res)
}

fn main() {
    // Dual-mode entrypoint: if invoked with `--mcp-stdio`, run headless native MCP server directly.
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--mcp-stdio") {
        let mut orch_home = roam_ops::default_guest_dir();
        for i in 0..args.len() {
            if args[i] == "--orch-home" {
                if let Some(p) = args.get(i + 1) {
                    orch_home = PathBuf::from(p);
                }
            }
        }
        mcp_server::run_stdio(orch_home);
        return;
    }

    tauri::Builder::default()
        .manage(AppState {
            token: Mutex::new(None),
        })
        .invoke_handler(tauri::generate_handler![
            get_status,
            mount_guest,
            restart_workbuddy,
            copy_guest_prompt,
            open_guest_folder,
            open_url,
            leave_guest
        ])
        .run(tauri::generate_context!())
        .expect("error while running OrchRoam application");
}
