//! Device-local opt-in for GitHub OAuth. A normal guest never touches the
//! credential store. Only account identifiers go into the local index.
use crate::{github_api, memory_store, roam_ops, AccountAuth, AppState};
use std::{collections::BTreeMap, fs, path::PathBuf, sync::Mutex};
use tauri::{AppHandle, Manager};

const SERVICE: &str = "com.qiuses.orchroam.github.oauth";
const STORE_ERROR: &str = "系统凭据库不可用或访问被拒绝。请检查系统权限，仍可继续本地工作。";
const INDEX_ERROR: &str = "无法读写本机的登录偏好，请检查应用数据目录。";
const EXPIRED: &str = "本机授权已失效，请重新授权 GitHub。";
type Index = BTreeMap<String, u64>;
static GATE: Mutex<()> = Mutex::new(());

pub fn lock() -> Result<std::sync::MutexGuard<'static, ()>, String> {
    GATE.lock().map_err(|_| "登录状态不可用，请重新启动应用。".to_string())
}

#[cfg(target_os = "macos")]
mod native {
    use super::*;
    use security_framework::passwords::*;
    const NOT_FOUND: i32 = -25300; // errSecItemNotFound

    pub fn put(id: &str, data: &[u8]) -> Result<(), String> {
        set_generic_password(SERVICE, id, data).map_err(|_| STORE_ERROR.into())
    }
    pub fn get(id: &str) -> Result<Vec<u8>, String> {
        get_generic_password(SERVICE, id)
            .map_err(|e| if e.code() == NOT_FOUND { EXPIRED } else { STORE_ERROR }.into())
    }
    pub fn delete(id: &str) -> Result<(), String> {
        match delete_generic_password(SERVICE, id) {
            Ok(()) => Ok(()),
            Err(e) if e.code() == NOT_FOUND => Ok(()),
            Err(_) => Err(STORE_ERROR.into()),
        }
    }
}

#[cfg(windows)]
mod native {
    use super::*;
    use windows_sys::Win32::{Foundation::{GetLastError, ERROR_NOT_FOUND}, Security::Credentials::*};

    fn target(id: &str) -> Vec<u16> {
        format!("{SERVICE}/{id}").encode_utf16().chain(Some(0)).collect()
    }
    pub fn put(id: &str, data: &[u8]) -> Result<(), String> {
        let mut name = target(id);
        let mut user: Vec<u16> = id.encode_utf16().chain(Some(0)).collect();
        // CredWriteW copies the buffers before returning. None of them are retained.
        let mut entry: CREDENTIALW = unsafe { std::mem::zeroed() };
        entry.Type = CRED_TYPE_GENERIC;
        entry.TargetName = name.as_mut_ptr();
        entry.UserName = user.as_mut_ptr();
        entry.Persist = CRED_PERSIST_LOCAL_MACHINE;
        entry.CredentialBlobSize = u32::try_from(data.len()).map_err(|_| STORE_ERROR)?;
        entry.CredentialBlob = data.as_ptr().cast_mut();
        if unsafe { CredWriteW(&entry, 0) } == 0 { return Err(STORE_ERROR.into()); }
        Ok(())
    }
    pub fn get(id: &str) -> Result<Vec<u8>, String> {
        let name = target(id);
        let mut ptr = std::ptr::null_mut();
        // One buffer owned by Credential Manager, including the nested blob.
        unsafe {
            if CredReadW(name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut ptr) == 0 {
                return Err(if GetLastError() == ERROR_NOT_FOUND { EXPIRED } else { STORE_ERROR }.into());
            }
            let entry = ptr.as_ref().ok_or(STORE_ERROR)?;
            let result = if entry.CredentialBlob.is_null() || entry.CredentialBlobSize == 0 {
                Err(EXPIRED.into())
            } else {
                Ok(std::slice::from_raw_parts(entry.CredentialBlob, entry.CredentialBlobSize as usize).to_vec())
            };
            CredFree(ptr.cast());
            result
        }
    }
    pub fn delete(id: &str) -> Result<(), String> {
        let name = target(id);
        unsafe {
            if CredDeleteW(name.as_ptr(), CRED_TYPE_GENERIC, 0) == 0 && GetLastError() != ERROR_NOT_FOUND {
                return Err(STORE_ERROR.into());
            }
        }
        Ok(())
    }
}

#[cfg(not(any(target_os = "macos", windows)))]
mod native {
    pub fn get(_: &str) -> Result<Vec<u8>, String> { Err(super::STORE_ERROR.into()) }
    pub fn put(_: &str, _: &[u8]) -> Result<(), String> { Err(super::STORE_ERROR.into()) }
    pub fn delete(_: &str) -> Result<(), String> { Err(super::STORE_ERROR.into()) }
}

fn index_path() -> Result<PathBuf, String> {
    Ok(dirs::data_local_dir().ok_or(INDEX_ERROR)?.join("com.qiuses.orchroam").join("remembered.json"))
}

fn read_index() -> Result<Index, String> {
    match fs::read(index_path()?) {
        Ok(raw) => serde_json::from_slice(&raw).map_err(|_| INDEX_ERROR.into()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Index::new()),
        Err(_) => Err(INDEX_ERROR.into()),
    }
}

fn write_index(index: &Index) -> Result<(), String> {
    let path = index_path()?;
    if index.is_empty() {
        return match fs::remove_file(path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(_) => Err(INDEX_ERROR.into()),
        };
    }
    memory_store::atomic_write(&path, &serde_json::to_string(index).map_err(|_| INDEX_ERROR)?)
        .map_err(|_| INDEX_ERROR.into())
}

pub fn remembered() -> Vec<String> {
    read_index().unwrap_or_default().into_keys().collect()
}

fn login(id: &str) -> Result<&str, String> {
    id.strip_prefix("oauth:").filter(|s| !s.is_empty() && s.len() <= 39 &&
        s.bytes().all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-'))
        .ok_or_else(|| "请选择已挂载的 GitHub OAuth 账号。".into())
}

fn registered(id: &str) -> Result<(), String> {
    let name = login(id)?;
    check_registry(id, name, &roam_ops::default_guest_dir())
}

fn check_registry(id: &str, name: &str, root: &std::path::Path) -> Result<(), String> {
    let reg = roam_ops::read_capsules_registry(&root.join("capsules.json"))
        .ok_or("工作区记录不可用，请先检查工作目录。")?;
    let mut found = false;
    for c in reg.capsules.iter().filter(|c| c.account_id == id) {
        let dir = std::path::Path::new(&c.dir);
        if !name.eq_ignore_ascii_case(&c.owner_user) || dir.parent() != Some(root)
            || dir.is_symlink() || !dir.is_dir() || root.is_symlink()
            || !github_api::owned_repo_url(name, &c.repo_name)?.eq_ignore_ascii_case(&c.repo_url) {
            return Err("本地工作区与账号不匹配，已停止恢复登录。".into());
        }
        found = true;
    }
    if !found { return Err("该账号没有已挂载的工作区。".into()); }
    Ok(())
}

fn check_owner(id: &str, previous: Option<u64>, user: &github_api::UserIdentity) -> Result<(), String> {
    if !login(id)?.eq_ignore_ascii_case(&user.login) || user.id == 0 || previous.is_some_and(|n| n != user.id) {
        return Err(format!("授权账号与 @{} 不匹配，请切换 GitHub 账号后重试。", login(id)?));
    }
    Ok(())
}

// Called under GATE, after sync checks and before any local copies are removed.
pub fn forget(only: Option<&str>) -> Result<(), String> {
    let mut index = read_index()?;
    let mut changed = false;
    for id in index.keys().cloned().collect::<Vec<_>>() {
        if only.is_some_and(|wanted| wanted != id) { continue; }
        login(&id)?;
        native::delete(&id)?;
        index.remove(&id);
        changed = true;
    }
    if changed { write_index(&index)?; }
    Ok(())
}

fn remember(id: &str, token: &str, uid: u64) -> Result<(), String> {
    let mut index = read_index()?;
    let prior = index.insert(id.to_owned(), uid);
    native::put(id, token.as_bytes())?;
    if let Err(e) = write_index(&index) {
        if prior.is_none() { native::delete(id)?; }
        return Err(e);
    }
    Ok(())
}

#[tauri::command]
pub async fn set_remembered(app: AppHandle, account_id: String, enabled: bool) -> Result<(), String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = lock()?;
        login(&account_id)?;
        if !enabled { return forget(Some(&account_id)); }
        registered(&account_id)?;
        let state = app.state::<AppState>();
        let acc = crate::selected_account(&state.accounts, &account_id)?;
        let who = github_api::verified_identity(&acc.token)?;
        check_owner(&account_id, read_index()?.get(&account_id).copied(), &who)?;
        remember(&account_id, &acc.token, who.id)
    }).await.map_err(|e| e.to_string())?
}

#[tauri::command]
pub async fn resume_github(app: AppHandle, account_id: String, saved: bool, remember_device: bool) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = lock()?;
        let state = app.state::<AppState>();
        registered(&account_id)?;
        let previous = read_index()?.get(&account_id).copied();
        let token = if saved {
            if previous.is_none() { return Err("此账号未在本机记住登录。".to_string()); }
            String::from_utf8(native::get(&account_id)?).map_err(|_| EXPIRED)?
        } else {
            state.pending_oauth_token.lock().map_err(|_| "授权不可用")?.take().ok_or(EXPIRED)?
        };
        let who = github_api::verified_identity(&token)?;
        check_owner(&account_id, previous, &who)?;
        registered(&account_id)?;
        let mut message = format!("@{} 已恢复连接，本地工作区保持不变。", who.login);
        if !saved {
            let result = if remember_device { remember(&account_id, &token, who.id) } else { forget(Some(&account_id)) };
            if let Err(e) = result { message.push_str(&format!("未能更新登录偏好。{e}")); }
        }
        state.accounts.lock().map_err(|_| "账号状态不可用")?.insert(account_id.clone(), AccountAuth {
            id: account_id, username: who.login, auth_type: "oauth".into(), token,
        });
        Ok(message)
    }).await.map_err(|e| e.to_string())?
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resume_requires_matching_login_and_stable_user_id() {
        let identity = github_api::UserIdentity { id: 17, login: "Alice".into() };
        assert!(check_owner("oauth:alice", None, &identity).is_ok());
        assert!(check_owner("oauth:alice", Some(17), &identity).is_ok());
        assert!(check_owner("oauth:alice", Some(42), &identity).is_err());
        for other in ["oauth:bob", "pat:alice", "", "oauth:", "oauth:alice/other", "oauth:ALICE"] {
            assert!(check_owner(other, None, &identity).is_err());
        }
    }

    #[test]
    fn recovery_preserves_existing_repos_and_pending_edits() {
        let root=std::env::temp_dir().join(crate::jobs::gen_id("resume-test"));
        let mut entries = vec![];
        for slug in ["identity","notes"] {
            let dir=root.join(slug);
            fs::create_dir_all(&dir).unwrap();
            fs::write(dir.join("PROJECT.md"),"local only").unwrap();
            entries.push(serde_json::json!({"slug":slug,"skill":format!("orch-{slug}"),
                "repo_name":format!("Alice/{slug}"),"repo_url":format!("https://github.com/Alice/{slug}.git"),
                "account_id":"oauth:alice","owner_user":"Alice","dir":dir}));
        }
        let registry=root.join("capsules.json");
        let mut meta = serde_json::json!({"default_slug":"identity","capsules":entries});
        let write=|value: &serde_json::Value| fs::write(&registry,value.to_string()).unwrap();
        write(&meta);
        let check=|| check_registry("oauth:alice","alice",&root);
        assert!(check().is_ok());
        assert!(check_registry("oauth:bob","bob",&root).is_err());
        assert_eq!(fs::read_to_string(&registry).unwrap(),meta.to_string());
        assert_eq!(fs::read_to_string(root.join("notes/PROJECT.md")).unwrap(),"local only");
        meta["capsules"][1]["repo_url"]=serde_json::json!("https://github.com/Bob/notes.git");
        write(&meta);
        assert!(check().is_err());
        meta["capsules"][1]["repo_url"]=serde_json::json!("https://github.com/Alice/notes.git");
        meta["capsules"][1]["dir"]=serde_json::json!(root.join("missing"));
        write(&meta);
        assert!(check().is_err());
        fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn oauth_secret_stays_out_of_webview_and_preferences() {
        let response=github_api::DeviceFlowPoll{status:"authorized".into(),access_token:Some("test-only-value".into()),message:"ok".into(),retry_after:None};
        let json=serde_json::to_string(&response).unwrap();
        assert!(!json.contains("access_token") && !json.contains("test-only-value"));
        let ids=Index::from([("oauth:alice".to_string(),17)]);
        assert_eq!(serde_json::to_string(&ids).unwrap(),r#"{"oauth:alice":17}"#);
    }

    #[cfg(any(target_os="macos",windows))]
    #[test]
    #[ignore = "only run on an isolated runner, with a unique synthetic entry"]
    fn synthetic_credential_round_trip() {
        let key = crate::jobs::gen_id("test-only");
        let result = (|| -> Result<(), String> {
            native::put(&key,b"synthetic-first")?;
            assert_eq!(native::get(&key)?,b"synthetic-first");
            native::put(&key,b"synthetic-second")?;
            assert_eq!(native::get(&key)?,b"synthetic-second");
            Ok(())
        })();
        native::delete(&key).unwrap();
        result.unwrap();
        assert_eq!(native::get(&key).unwrap_err(),EXPIRED);
        native::delete(&key).unwrap();
    }
}
