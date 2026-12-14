mod habits;
use crate::sync_guard::{digest, snapshot, Snapshot};
use crate::roam_ops::parse_repo_name;
use crate::orchestration::{self, CapsuleMeta};
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

pub const GITHUB_CLIENT_ID: &str = "Ov23lipdus1D65SCGdHw";

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceFlowStart {
    pub device_code: String,
    pub user_code: String,
    pub verification_uri: String,
    pub expires_in: u64,
    pub interval: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeviceFlowPoll {
    /// "pending" | "slow_down" | "authorized" | "expired" | "denied"
    pub status: String,
    #[serde(skip_serializing)]
    pub access_token: Option<String>,
    pub message: String,
    pub retry_after: Option<u64>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveredRepo {
    pub full_name: String,
    pub name: String,
    pub slug: String,
    pub clone_url: String,
    pub private: bool,
    pub default_branch: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiSyncMeta {
    pub owner: String,
    pub repo: String,
    pub branch: String,
    baseline: Snapshot,
    #[serde(default)]
    rows: std::collections::BTreeMap<String, Snapshot>,
}

fn split_owner_repo(repo_url: &str) -> Result<(String, String), String> {
    let name = parse_repo_name(repo_url);
    let mut parts = name.split('/');
    let owner = parts.next().unwrap_or("").trim();
    let repo = parts.next().unwrap_or("").trim();
    if owner.is_empty() || repo.is_empty() {
        return Err("无法解析 GitHub 仓库名，请使用 https://github.com/<用户名>/<仓库名>.git 格式".to_string());
    }
    Ok((owner.to_string(), repo.to_string()))
}

fn friendly_http_err(err: ureq::Error) -> String {
    match err {
        ureq::Error::Status(401, _) => "密钥无效或已过期（HTTP 401），请核对 Fine-Grained Token 是否复制完整。".to_string(),
        ureq::Error::Status(403, _) => "权限不足（HTTP 403），请确认 Token 已授予该仓库 Contents: Read and write 权限。".to_string(),
        ureq::Error::Status(404, _) => "仓库不存在或当前 Token 无权访问该私有仓库（HTTP 404），请核对仓库地址拼写。".to_string(),
        ureq::Error::Status(code, resp) => {
            let body = resp.into_string().unwrap_or_default();
            format!("GitHub API 返回错误 HTTP {}：{}", code, body.chars().take(200).collect::<String>())
        }
        ureq::Error::Transport(t) => format!("网络连接 GitHub 失败（请检查网络/代理）：{}", t),
    }
}

fn api_get_json(url: &str, token: Option<&str>) -> Result<Value, String> {
    let mut req = ureq::get(url)
        .set("User-Agent", "OrchRoam/2.3")
        .set("Accept", "application/vnd.github+json");
    if let Some(tok) = token.filter(|s| !s.trim().is_empty()) {
        req = req.set("Authorization", &format!("Bearer {}", tok.trim()));
    }
    req.call()
        .map_err(friendly_http_err)?
        .into_json::<Value>()
        .map_err(|e| format!("解析 GitHub 响应失败: {}", e))
}

pub fn check_repo_via_api(repo_url: &str, token: Option<&str>) -> Result<(String, String), String> {
    let (owner, repo) = split_owner_repo(repo_url)?;
    let url = format!("https://api.github.com/repos/{}/{}", owner, repo);
    let val = api_get_json(&url, token)?;
    let branch = val
        .get("default_branch")
        .and_then(|v| v.as_str())
        .unwrap_or("main")
        .to_string();
    Ok((format!("{}/{}", owner, repo), branch))
}

/// Download repository files from a GitHub repo via REST API (zero `git` binary needed!).
pub fn download_repo_via_api(repo_url: &str, token: &str, dest_dir: &Path) -> Result<ApiSyncMeta, String> {
    let (owner, repo) = split_owner_repo(repo_url)?;
    let (_, branch) = check_repo_via_api(repo_url, Some(token))?;
    download_at(owner, repo, branch.clone(), &branch, token, dest_dir)
}

fn download_at(owner: String, repo: String, branch: String, rev: &str, token: &str, dest_dir: &Path) -> Result<ApiSyncMeta, String> {
    let tree_url = format!(
        "https://api.github.com/repos/{}/{}/git/trees/{}?recursive=1",
        owner, repo, encode_path(rev)
    );
    let tree_val = api_get_json(&tree_url, Some(token))?;
    if tree_val["truncated"].as_bool() == Some(true) {
        return Err("仓库文件树不完整，请使用 Git 挂载".into());
    }
    let items = tree_val
        .get("tree")
        .and_then(|v| v.as_array())
        .ok_or_else(|| "无法读取仓库文件树".to_string())?;

    for item in items {
        if item.get("type").and_then(|v| v.as_str()) != Some("blob") {
            continue;
        }
        let Some(rel_path) = item.get("path").and_then(|v| v.as_str()) else {
            continue;
        };
        let sha = item["sha"].as_str().filter(|s| s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or("远端文件缺少摘要")?;
        let blob_url = format!("https://api.github.com/repos/{owner}/{repo}/git/blobs/{sha}");
        if rel_path.split('/').any(|part| matches!(part, "" | "." | ".." | ".git") || part.contains(['\\', ':'])) {
            return Err("仓库路径无效".into());
        }
        // Do not establish a baseline for an incomplete download.
        if item.get("size").and_then(|v| v.as_u64()).unwrap_or(0) > 1_000_000 {
            return Err(format!("文件 {rel_path} 超出免 Git 同步上限，请使用 Git 挂载"));
        }
        let blob = api_get_json(&blob_url, Some(token))?;
        if blob["encoding"] != "base64" || !blob["content"].is_string() { return Err("文件内容不完整".into()); }
        let raw_b64 = blob
            .get("content")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .replace('\n', "");
        let bytes = B64
            .decode(raw_b64.as_bytes())
            .map_err(|e| format!("解码文件 {} 失败: {}", rel_path, e))?;

        let target = dest_dir.join(rel_path);
        if let Some(parent) = target.parent() {
            fs::create_dir_all(parent).map_err(|e| e.to_string())?;
        }
        fs::write(&target, bytes).map_err(|e| format!("写入 {} 失败: {}", rel_path, e))?;
    }

    let meta = ApiSyncMeta {
        owner,
        repo,
        branch,
        baseline: snapshot(dest_dir)?,
        rows: record_baselines(dest_dir),
    };
    let meta_txt = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
    fs::write(dest_dir.join(".orchroam-api-sync.json"), meta_txt).map_err(|e| e.to_string())?;
    Ok(meta)
}

fn encode_path(path: &str) -> String {
    let mut out = String::new();
    for byte in path.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_./~".contains(&byte) {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

pub(crate) fn dialogue_at(root: &Path, rel: &str, rev: &str, token: &str) -> Result<Vec<u8>, String> {
    let mut pinned = load_meta(root)?;
    pinned.branch = rev.into();
    fetch_file_content_and_sha(&pinned, rel, token)?
        .map(|(bytes,_)| bytes).ok_or_else(||"远端提交中未找到这份对话。".into())
}

fn fetch_file_content_and_sha(
    meta: &ApiSyncMeta,
    rel_path: &str,
    token: &str,
) -> Result<Option<(Vec<u8>, String)>, String> {
    let url = format!(
        "https://api.github.com/repos/{}/{}/contents/{}?ref={}",
        meta.owner, meta.repo, encode_path(rel_path), encode_path(&meta.branch)
    );
    let resp = ureq::get(&url)
        .set("User-Agent", "OrchRoam/2.3")
        .set("Accept", "application/vnd.github+json")
        .set("Authorization", &format!("Bearer {}", token.trim()))
        .call();

    match resp {
        Ok(r) => {
            let val = r.into_json::<Value>().map_err(|e| e.to_string())?;
            let sha = val.get("sha").and_then(|v| v.as_str()).unwrap_or("").to_string();
            let b64 = val
                .get("content")
                .and_then(|v| v.as_str())
                .unwrap_or("")
                .replace('\n', "");
            if sha.is_empty() || val["encoding"] != "base64" {
                return Err(format!("无法确认远端文件 {rel_path}"));
            }
            let bytes = B64.decode(b64.as_bytes()).map_err(|e| e.to_string())?;
            Ok(Some((bytes, sha)))
        }
        Err(ureq::Error::Status(404, _)) => Ok(None),
        Err(e) => Err(friendly_http_err(e)),
    }
}

fn put_file_via_api(
    meta: &ApiSyncMeta,
    rel_path: &str,
    content: &[u8],
    sha: Option<&str>,
    token: &str,
) -> Result<(), String> {
    let url = format!(
        "https://api.github.com/repos/{}/{}/contents/{}",
        meta.owner, meta.repo, encode_path(rel_path)
    );
    let mut body = json!({
        "message": format!("chore(memory): sync {} via OrchRoam (API)", rel_path),
        "content": B64.encode(content),
        "branch": meta.branch
    });
    if let Some(s) = sha.filter(|x| !x.is_empty()) {
        body["sha"] = json!(s);
    }
    ureq::put(&url)
        .set("User-Agent", "OrchRoam/2.3")
        .set("Accept", "application/vnd.github+json")
        .set("Authorization", &format!("Bearer {}", token.trim()))
        .send_json(body)
        .map_err(friendly_http_err)?;
    Ok(())
}

fn load_meta(root: &Path) -> Result<ApiSyncMeta, String> {
    let raw = fs::read(root.join(".orchroam-api-sync.json"))
        .map_err(|e| format!("无法读取同步基线：{e}"))?;
    serde_json::from_slice(&raw).map_err(|_| "缺少有效同步基线，请备份工作副本后重新挂载".into())
}

fn changed(before: &Snapshot, now: &Snapshot) -> Vec<String> {
    before.keys().chain(now.keys()).collect::<std::collections::BTreeSet<_>>()
        .into_iter().filter(|p| before.get(*p) != now.get(*p)).cloned().collect()
}

pub fn api_changes(root: &Path) -> Result<Vec<String>, String> {
    let mut files = changed(&load_meta(root)?.baseline, &snapshot(root)?);
    if root.join(".orchroam-habit-sync.json").try_exists().map_err(|e| e.to_string())? {
        files.push("待核对的习惯提交".into());
    }
    Ok(files)
}

const RECORD_FILES: [&str; 2] = ["memory/decisions.jsonl", "memory/procedures.jsonl"];

fn record_baselines(root: &Path) -> std::collections::BTreeMap<String, Snapshot> {
    // Legacy records without stable IDs remain readable, but cannot be auto-merged.
    RECORD_FILES.into_iter().filter_map(|rel| {
        let body = fs::read_to_string(root.join(rel)).ok()?;
        Some((rel.to_owned(), crate::memory_merge::record_hashes(&body).ok()?))
    }).collect()
}

/// Compare against mount-time bytes. Never overwrite a concurrent edit, even on retry.
pub fn push_memory_via_api(root: &Path, token: &str) -> Result<usize, String> {
    let mut meta = load_meta(root)?;
    let grouped = habits::push(root, &mut meta, token)?;
    let other = sync_api_files(root,
        |meta, rel| fetch_file_content_and_sha(meta, rel, token),
        |meta, rel, bytes, sha| put_file_via_api(meta, rel, bytes, sha, token))?;
    Ok(grouped + other)
}

fn sync_api_files(
    root: &Path,
    mut fetch: impl FnMut(&ApiSyncMeta, &str) -> Result<Option<(Vec<u8>, String)>, String>,
    mut put: impl FnMut(&ApiSyncMeta, &str, &[u8], Option<&str>) -> Result<(), String>,
) -> Result<usize, String> {
    let mut meta = load_meta(root)?;
    let now = snapshot(root)?;
    let paths = changed(&meta.baseline, &now);
    if paths.iter().any(|p| p == crate::memory_merge::EVENTS) {
        return Err("出现新的习惯事件，请重试同步".into());
    }
    for rel in &paths {
        if !now.contains_key(rel) {
            return Err(format!("免 Git 模式暂不自动删除远端文件：{rel}，已保留工作副本"));
        }
        let bytes = fs::read(root.join(rel)).map_err(|e| e.to_string())?;
        if bytes.len() > 1_000_000 || digest(&bytes) != now[rel] {
            return Err(format!("{rel} 过大或同步期间发生变化，已停止清理"));
        }
        let remote = fetch(&meta, rel)?;
        let current = remote.as_ref().map(|(data, _)| digest(data));
        let mut merged = None;
        if current.as_ref() != now.get(rel) && current.as_ref() != meta.baseline.get(rel) {
            let conflict = || format!("远端已改动 {rel}，保留本地副本，请先处理冲突");
            if !RECORD_FILES.contains(&rel.as_str()) {
                return Err(conflict());
            }
            let (other, _) = remote.as_ref().ok_or_else(conflict)?;
            let empty = Snapshot::new();
            let before = if meta.baseline.contains_key(rel) {
                meta.rows.get(rel).ok_or_else(conflict)?
            } else {
                &empty
            };
            let body = crate::memory_merge::records_from_hashes(
                before,
                std::str::from_utf8(&bytes).map_err(|_| conflict())?,
                std::str::from_utf8(other).map_err(|_| conflict())?,
            ).map_err(|e| format!("{rel}：{e}"))?;
            merged = Some(body);
        }
        let payload = merged.as_ref().map(|s| s.as_bytes()).unwrap_or(&bytes);
        if payload.len() > 1_000_000 {
            return Err(format!("合并后的 {rel} 超出免 Git 同步上限"));
        }
        if remote.as_ref().map(|(data, _)| data.as_slice()) != Some(payload) {
            put(&meta, rel, payload, remote.as_ref().map(|(_, sha)| sha.as_str()))?;
            let verified = fetch(&meta, rel)?;
            if verified.as_ref().map(|(data, _)| data.as_slice()) != Some(payload) {
                return Err(format!("无法确认远端写入 {rel}，已停止清理"));
            }
        }
        if let Some(body) = &merged {
            crate::memory_store::install_synced_records(root, rel, &bytes, body)?;
        }
        if RECORD_FILES.contains(&rel.as_str()) {
            meta.rows.remove(rel);
            if let Some(rows) = std::str::from_utf8(payload).ok()
                .and_then(|body| crate::memory_merge::record_hashes(body).ok()) {
                meta.rows.insert(rel.clone(), rows);
            }
        }
        meta.baseline.insert(rel.clone(), digest(payload));
    }
    save_meta(root, &meta)?;
    Ok(paths.len())
}

fn save_meta(root: &Path, meta: &ApiSyncMeta) -> Result<(), String> {
    let tmp = root.join(".orchroam-api-sync.json.tmp");
    fs::write(&tmp, serde_json::to_vec(&meta).map_err(|e| e.to_string())?).map_err(|e| e.to_string())?;
    fs::rename(tmp, root.join(".orchroam-api-sync.json")).map_err(|e| e.to_string())?;
    Ok(())
}

fn install_remote(root: &Path, scratch: &Path, mut local: ApiSyncMeta, remote: ApiSyncMeta) -> Result<(), String> {
    let now = snapshot(root)?;
    let mut plan = Vec::new();
    for rel in changed(&local.baseline, &remote.baseline) {
        if now.get(&rel) == remote.baseline.get(&rel) { continue; }
        if now.get(&rel) != local.baseline.get(&rel) {
            return Err(format!("{rel} 两端有不同改动，已保留两端版本。请使用双向同步或手动处理。"));
        }
        let hash = remote.baseline.get(&rel)
            .ok_or_else(|| format!("云端已删除 {rel}，免 Git 模式保留本地文件，请手动核对。"))?;
        let bytes = fs::read(scratch.join(&rel)).map_err(|e| e.to_string())?;
        if &digest(&bytes) != hash { return Err("下载校验失败".into()); }
        plan.push((rel, bytes));
    }
    let _guard = crate::memory_store::acquire_lock(root)?;
    if snapshot(root)? != now { return Err("拉取时本机有新改动，请重试。".into()); }
    for (rel, bytes) in plan {
        let path = root.join(&rel);
        fs::create_dir_all(path.parent().unwrap()).map_err(|e| e.to_string())?;
        let tmp = root.join(".orchroam-download.tmp");
        fs::OpenOptions::new().create_new(true).write(true).open(&tmp)
            .and_then(|mut f| std::io::Write::write_all(&mut f, &bytes)).map_err(|e| e.to_string())?;
        let current = match fs::read(&path) {
            Ok(data) => Some(digest(&data)),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
            Err(e) => return Err(e.to_string()),
        };
        if current.as_ref() != now.get(&rel) {
            let _ = fs::remove_file(&tmp);
            return Err(format!("{rel} 刚刚有新改动，请重试。"));
        }
        fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
    }
    local.baseline = remote.baseline;
    local.rows = remote.rows;
    save_meta(root, &local)
}

pub fn synchronize_api(root: &Path, repo: &str, token: &str, direction: crate::sync_guard::Direction)
    -> Result<crate::sync_guard::Receipt, String> {
    use crate::sync_guard::{Direction, Receipt};
    let mut local = load_meta(root)?;
    if !format!("{}/{}",local.owner,local.repo).eq_ignore_ascii_case(repo) {
        return Err("工作副本与登记的仓库不一致。".into());
    }
    if direction != Direction::Download {
        push_memory_via_api(root,token)?;
        local = load_meta(root)?;
    }
    let url = format!("https://api.github.com/repos/{repo}/commits/{}", encode_path(&local.branch));
    let rev = api_get_json(&url, Some(token))?["sha"].as_str().ok_or("无法确认云端提交")?.to_owned();
    if direction != Direction::Upload {
        let scratch = std::env::temp_dir().join(crate::jobs::gen_id("orch-pull"));
        let mut make = fs::DirBuilder::new();
        #[cfg(unix)] { use std::os::unix::fs::DirBuilderExt; make.mode(0o700); }
        make.create(&scratch).map_err(|e| e.to_string())?;
        struct Cleanup(std::path::PathBuf);
        impl Drop for Cleanup { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
        let _cleanup = Cleanup(scratch.clone());
        let remote = download_at(local.owner.clone(), local.repo.clone(), local.branch.clone(), &rev, token, &scratch)?;
        install_remote(root, &scratch, local, remote)?;
    }
    let pending = api_changes(root)?.len();
    if direction != Direction::Download && pending != 0 { return Err("仍有本机改动未确认，请重试。".into()); }
    let message = match direction {
        Direction::Upload => "已上传并核对改动文件。",
        Direction::Download => "已合入云端文件，未上传本地改动。",
        Direction::Both => "双向同步完成，已核对两端版本。",
    };
    Ok(Receipt { revision:rev, pending, message:message.into() })
}

pub fn start_device_flow() -> Result<DeviceFlowStart, String> {
    let resp = ureq::post("https://github.com/login/device/code")
        .set("Accept", "application/json")
        .set("User-Agent", "OrchRoam/3.0")
        .send_form(&[("client_id", GITHUB_CLIENT_ID), ("scope", "repo")])
        .map_err(friendly_http_err)?
        .into_json::<Value>()
        .map_err(|e| format!("解析 Device Flow 响应失败: {}", e))?;

    if let Some(err) = resp.get("error").and_then(|v| v.as_str()) {
        let desc = resp.get("error_description").and_then(|v| v.as_str()).unwrap_or(err);
        return Err(format!("启动 GitHub 登录失败：{}", desc));
    }

    Ok(DeviceFlowStart {
        device_code: resp["device_code"].as_str().unwrap_or("").to_string(),
        user_code: resp["user_code"].as_str().unwrap_or("").to_string(),
        verification_uri: resp["verification_uri"]
            .as_str()
            .unwrap_or("https://github.com/login/device")
            .to_string(),
        expires_in: resp["expires_in"].as_u64().unwrap_or(900),
        interval: resp["interval"].as_u64().unwrap_or(5),
    })
}

pub fn poll_device_flow(device_code: &str) -> Result<DeviceFlowPoll, String> {
    let resp = ureq::post("https://github.com/login/oauth/access_token")
        .timeout(std::time::Duration::from_secs(15))
        .set("Accept", "application/json")
        .set("User-Agent", "OrchRoam/3.0")
        .send_form(&[
            ("client_id", GITHUB_CLIENT_ID),
            ("device_code", device_code),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ])
        .map_err(friendly_http_err)?
        .into_json::<Value>()
        .map_err(|e| format!("解析授权状态失败: {}", e))?;

    if let Some(tok) = resp.get("access_token").and_then(|v| v.as_str()) {
        return Ok(DeviceFlowPoll {
            status: "authorized".to_string(),
            access_token: Some(tok.to_string()),
            message: "GitHub 授权成功！".to_string(),
            retry_after: None,
        });
    }

    let err = resp.get("error").and_then(|v| v.as_str()).unwrap_or("authorization_pending");
    let server_interval = resp.get("interval").and_then(|v| v.as_u64());
    match err {
        "authorization_pending" => Ok(DeviceFlowPoll {
            status: "pending".to_string(),
            access_token: None,
            message: "等待浏览器确认授权...".to_string(),
            retry_after: server_interval,
        }),
        "slow_down" => {
            let next_sec = server_interval.unwrap_or(10);
            Ok(DeviceFlowPoll {
                status: "slow_down".to_string(),
                access_token: None,
                message: format!("正在同步 GitHub 授权状态（{}秒后重试）...", next_sec + 1),
                retry_after: Some(next_sec),
            })
        }
        "expired_token" => Ok(DeviceFlowPoll {
            status: "expired".to_string(),
            access_token: None,
            message: "配对码已过期，请重新点击登录".to_string(),
            retry_after: None,
        }),
        "access_denied" => Ok(DeviceFlowPoll {
            status: "denied".to_string(),
            access_token: None,
            message: "已取消授权".to_string(),
            retry_after: None,
        }),
        other => Err(format!("GitHub 登录返回错误：{}", other)),
    }
}

#[derive(Deserialize)]
pub struct UserIdentity {
    pub id: u64,
    pub login: String,
}

/// Only revalidate identity. Recovery never fetches, clones or pushes a project.
pub fn verified_identity(token: &str) -> Result<UserIdentity, String> {
    if token.trim().is_empty() { return Err("请重新授权 GitHub。".into()); }
    let req = ureq::AgentBuilder::new().redirects(0)
        .timeout(std::time::Duration::from_secs(8)).build()
        .get("https://api.github.com/user")
        .set("User-Agent", "OrchRoam")
        .set("Accept", "application/vnd.github+json")
        .set("Authorization", &format!("Bearer {}", token.trim()));
    match req.call() {
        Ok(resp) if resp.status() == 200 => resp.into_json::<UserIdentity>()
            .map_err(|_| "无法确认 GitHub 账号，请稍后重试。".into()),
        Err(ureq::Error::Status(401, _)) => Err("GitHub 授权已失效，请重新授权。".into()),
        _ => Err("暂时无法连接或验证 GitHub，请稍后重试。".into()),
    }
}

pub fn fetch_github_username(token: &str) -> Result<String, String> {
    let val = api_get_json("https://api.github.com/user", Some(token))?;
    Ok(val
        .get("login")
        .and_then(|v| v.as_str())
        .unwrap_or("GitHub User")
        .to_string())
}

pub fn derive_capsule_slug(repo_name: &str) -> String {
    let lower = repo_name.trim().to_lowercase();
    let stripped = lower
        .strip_prefix("orchestrator-")
        .or_else(|| lower.strip_prefix("orchestrator_"))
        .or_else(|| lower.strip_prefix("orch-"))
        .or_else(|| lower.strip_prefix("orch_"))
        .unwrap_or(&lower);
    let clean: String = stripped
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || c == '-' { c } else { '-' })
        .collect();
    let trimmed = clean.trim_matches('-').to_string();
    if trimmed.is_empty() {
        "main".to_string()
    } else {
        trimmed
    }
}

pub fn list_user_repos(token: &str, include_other: bool) -> Result<(String, Vec<DiscoveredRepo>), String> {
    let username = fetch_github_username(token)?;
    let repos = discover_pages(include_other, |page| {
        let endpoint = format!("https://api.github.com/user/repos?per_page=100&sort=updated&affiliation=owner&page={page}");
        api_get_json(&endpoint, Some(token))
    })?;
    Ok((username, repos))
}

fn discover_pages(include_other: bool, mut fetch: impl FnMut(u32) -> Result<Value, String>)
    -> Result<Vec<DiscoveredRepo>, String>
{
    let mut out = Vec::new();
    let mut seen = std::collections::HashSet::new();
    for page in 1.. {
        let val = fetch(page)?;
        let arr = val.as_array().ok_or_else(|| "无法读取仓库列表".to_string())?;
        let before = seen.len();
        for repo in parse_repo_page(arr, include_other) {
            if seen.insert(repo.full_name.to_lowercase()) { out.push(repo); }
        }
        // Only the explicit picker scans beyond the first page.
        if !include_other || arr.len() < 100 || seen.len() == before { break; }
    }
    Ok(out)
}

fn parse_repo_page(arr: &[Value], include_other: bool) -> Vec<DiscoveredRepo> {
    let mut out = Vec::new();
    for item in arr {
        let name = item.get("name").and_then(|v| v.as_str()).unwrap_or("");
        let lower = name.to_lowercase();
        // Exclude the public launcher and public blank template itself
        if lower == "orch-roam" || lower == "orchestrator-template" {
            continue;
        }
        let topics: Vec<String> = item
            .get("topics")
            .and_then(|v| v.as_array())
            .map(|a| a.iter().filter_map(|x| x.as_str().map(|s| s.to_lowercase())).collect())
            .unwrap_or_default();

        let is_orch = (item["private"] == true && item["description"] == CAPSULE_DESCRIPTION)
            || lower == "orchestrator"
            || lower.contains("orchestrator")
            || lower.starts_with("orch-")
            || lower.starts_with("orch_")
            || topics.iter().any(|t| t == "orch-capsule" || t == "personal-orchestrator");

        if !is_orch && !include_other {
            continue;
        }
        out.push(DiscoveredRepo {
            full_name: item.get("full_name").and_then(|v| v.as_str()).unwrap_or(name).to_string(),
            name: name.to_string(),
            slug: derive_capsule_slug(name),
            clone_url: item.get("clone_url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
            private: item.get("private").and_then(|v| v.as_bool()).unwrap_or(true),
            default_branch: item.get("default_branch").and_then(|v| v.as_str()).unwrap_or("main").to_string(),
            updated_at: item.get("updated_at").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        });
    }
    out
}

/// Only construct a GitHub HTTPS URL from a repository owned by the selected
/// account. Never pass a caller-controlled URL to git with a stored credential.
pub fn owned_repo_url(owner: &str, full_name: &str) -> Result<String, String> {
    let (login, repo) = full_name.split_once('/').ok_or("请选择账号下的项目仓库")?;
    if login.is_empty() || !login.eq_ignore_ascii_case(owner)
        || !login.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
        || matches!(repo, "" | "." | "..")
        || !repo.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
    {
        return Err("仓库与所选账号不匹配，请刷新列表后重试".into());
    }
    Ok(format!("https://github.com/{login}/{repo}.git"))
}


fn create_error(body: &str) -> String {
    let json = serde_json::from_str::<Value>(body).unwrap_or_default();
    let duplicate = |text: &str| text.to_ascii_lowercase().contains("name already exists");
    let taken = duplicate(json["message"].as_str().unwrap_or_default())
        || json["errors"].as_array().into_iter().flatten().any(|e| {
            duplicate(e.as_str().or_else(|| e["message"].as_str()).unwrap_or_default())
                || (e["field"] == "name" && e["code"] == "already_exists")
        });
    if taken {
        "此账号已有同名仓库，请选用已有库或修改名称（HTTP 422）".into()
    } else {
        "GitHub 未通过创建校验或暂时限制了请求。请检查仓库名称，稍后再试（HTTP 422）".into()
    }
}

const CAPSULE_DESCRIPTION: &str = "Private Personal Agent Orchestrator capsule created via OrchRoam";

pub fn validate_new_name(name: &str) -> Result<(), String> {
    if name.is_empty() {
        return Err("仓库名称不能为空".into());
    }
    let lower = name.to_ascii_lowercase();
    if name.len() > 100 || !name.bytes().any(|b| b.is_ascii_alphanumeric())
        || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        || lower.ends_with(".git") || matches!(lower.as_str(), "orch-roam" | "orchestrator-template")
    {
        return Err("请用 1–100 位英文字母、数字、点、短横线或下划线命名，至少含一个字母或数字。请避开应用、模板名称和 .git 后缀。".into());
    }
    Ok(())
}

// Store the role on GitHub before mounting. A shared template used to give
// every project a core identity and the same "my-core" command.
pub fn create_private_capsule(token: &str, owner: &str, meta: &CapsuleMeta) -> Result<DiscoveredRepo, String> {
    validate_new_name(&meta.display_name)?;
    let response = ureq::post("https://api.github.com/user/repos")
        .set("User-Agent", "OrchRoam")
        .set("Accept", "application/vnd.github+json")
        .set("Authorization", &format!("Bearer {}", token.trim()))
        .send_json(json!({
            "name": meta.display_name,
            "description": CAPSULE_DESCRIPTION,
            "private": true,
            "auto_init": true
        }))
        .map_err(|e| match e {
            ureq::Error::Status(422, resp) => create_error(&resp.into_string().unwrap_or_default()),
            other => friendly_http_err(other),
        })?;
    let resp = response.into_json::<Value>()
        .map_err(|_| "GitHub 已接受创建请求，无法读取结果。请先刷新列表，勿重复创建。")?;
    finish_creation(owner, meta, &resp, |target, bytes| {
        put_file_via_api(target, orchestration::CAPSULE_META_FILE, bytes, None, token)
    })
}

fn finish_creation(
    owner: &str, meta: &CapsuleMeta, resp: &Value,
    put: impl FnOnce(&ApiSyncMeta, &[u8]) -> Result<(), String>,
) -> Result<DiscoveredRepo, String> {
    let full_name = format!("{owner}/{}", meta.display_name);
    let branch = resp["default_branch"].as_str().unwrap_or("");
    if resp["private"] != true || branch.is_empty()
        || !resp["full_name"].as_str().is_some_and(|n| n.eq_ignore_ascii_case(&full_name))
    {
        return Err("无法确认新仓库的账号、私有状态或分支，已停止写入。请在 GitHub 核对。".into());
    }
    let clone_url = owned_repo_url(owner, &full_name)?;
    let target = ApiSyncMeta {
        owner: owner.to_string(), repo: meta.display_name.clone(), branch: branch.to_string(),
        baseline: Snapshot::new(), rows: Default::default(),
    };
    let body = serde_json::to_string_pretty(meta).map_err(|e| e.to_string())? + "\n";
    put(&target, body.as_bytes()).map_err(|e| format!(
        "私有库 {full_name} 已创建，但未能确认角色配置。请刷新并挂载已有库，在「仓库与账号」核对角色，勿重复创建。{e}"
    ))?;
    Ok(DiscoveredRepo {
        full_name, clone_url, private: true, name: meta.display_name.clone(),
        slug: derive_capsule_slug(&meta.display_name), default_branch: branch.to_string(),
        updated_at: resp["updated_at"].as_str().unwrap_or("").to_string(),
    })
}

#[cfg(test)]
mod sync_tests {
    use super::*;

    #[test]
    fn project_discovery_is_opt_in_paginated_and_account_scoped() {
        let repo = |name: &str| json!({
            "name":name, "full_name":format!("alice/{name}"),
            "clone_url":format!("https://github.com/alice/{name}.git")
        });
        let mut page: Vec<_> = (0..99).map(|i| repo(&format!("project{i}"))).collect();
        page.push(repo("Orchestrator"));
        let default = discover_pages(false, |_| Ok(json!(page))).unwrap();
        assert_eq!(default.len(), 1);
        assert_eq!(default[0].name, "Orchestrator");
        let all = discover_pages(true, |p| match p {
            1 => Ok(json!(page)),
            2 => Ok(json!([repo("Notebook"), repo("project1")])),
            _ => panic!("should have stopped"),
        }).unwrap();
        assert_eq!(all.len(), 101);
        let last = all.last().unwrap();
        assert_eq!(owned_repo_url("Alice", &last.full_name).unwrap(), last.clone_url);
        for name in ["bob/Notebook", "alice/../x", "alice/foo?bar", "https://outside.invalid/repo", "alice/"] {
            assert!(owned_repo_url("alice", name).is_err(), "{name}");
        }
    }

    #[test]
    fn private_capsule_has_a_role_before_first_mount_and_can_be_rediscovered() {
        let meta = CapsuleMeta {
            skill_alias:"alice-notes".into(), display_name:"Notes".into(), enabled_in_all:None,
            role:"workspace".into(), template:"blank".into(),
        };
        let mut repo = json!({"name":"Notes","full_name":"Alice/Notes","private":true,
            "description":CAPSULE_DESCRIPTION,"default_branch":"trunk"});
        let created = finish_creation("Alice", &meta, &repo, |target, bytes| {
            assert_eq!(target.branch, "trunk");
            let stored: CapsuleMeta = serde_json::from_slice(bytes).unwrap();
            assert_eq!(stored.role, "workspace");
            assert_eq!(stored.skill_alias, "alice-notes");
            assert_eq!(stored.enabled_in_all, None);
            Ok(())
        }).unwrap();
        assert_eq!(created.clone_url, "https://github.com/Alice/Notes.git");
        assert_eq!(parse_repo_page(&[repo.clone()], false).len(), 1);
        let error = finish_creation("Alice", &meta, &repo, |_,_| Err("offline".into())).unwrap_err();
        assert!(error.contains("勿重复创建") && error.contains("Alice/Notes"));
        assert!(finish_creation("Bob", &meta, &repo, |_,_| panic!()).is_err());
        repo["private"] = json!(false);
        assert!(finish_creation("Alice", &meta, &repo, |_,_| panic!()).is_err());
        assert!(parse_repo_page(&[repo], false).is_empty());
    }

    #[test]
    fn create_rejects_blank_and_distinguishes_name_conflicts() {
        for invalid in ["", "  ", "../a", "bad/name", "a b", "a.git", "工程", "orch-roam", &"x".repeat(101)] {
            assert!(validate_new_name(invalid).is_err(), "{invalid}");
        }
        assert!(validate_new_name("My_Work.2026-v1").is_ok());
        for body in [
            r#"{"message":"Could not clone: Name already exists on this account"}"#,
            r#"{"errors":[{"field":"name","code":"already_exists"}]}"#,
            r#"{"errors":["Name already exists"]}"#,
        ] {
            assert!(create_error(body).contains("已有同名"));
        }
        assert!(!create_error(r#"{"errors":[{"field":"name","code":"invalid"}]}"#).contains("同名"));
    }

    #[test]
    fn api_rechecks_remote_and_retries_without_overwriting() {
        assert_eq!(encode_path("sessions/中 #1.gz"), "sessions/%E4%B8%AD%20%231.gz");
        let dir = std::env::temp_dir().join(format!("orch-readback-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("PROFILE.md");
        fs::write(&file, "initial").unwrap();
        let meta = ApiSyncMeta {
            owner: "example".into(), repo: "fixture".into(), branch: "main".into(),
            baseline: snapshot(&dir).unwrap(),
            rows: record_baselines(&dir),
        };
        fs::write(dir.join(".orchroam-api-sync.json"), serde_json::to_vec(&meta).unwrap()).unwrap();
        fs::write(&file, "local").unwrap();
        let remote = |data: &str| Ok(Some((data.as_bytes().to_vec(), "sha".into())));
        assert!(sync_api_files(&dir, |_, _| remote("concurrent"),
            |_, _, _, _| panic!("must not overwrite remote edits")).is_err());
        let mut writes = 0;
        assert!(sync_api_files(&dir, |_, _| remote("initial"), |_, _, body, sha| {
            assert_eq!(sha, Some("sha"));
            assert_eq!(body, b"local");
            writes += 1;
            Ok(())
        }).is_err());
        assert_eq!(writes, 1);
        assert_eq!(api_changes(&dir).unwrap(), vec!["PROFILE.md"]);
        sync_api_files(&dir, |_, _| remote("local"),
            |_, _, _, _| panic!("retry must not upload twice")).unwrap();
        assert!(api_changes(&dir).unwrap().is_empty());
        assert_eq!(fs::read_to_string(file).unwrap(), "local");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn no_git_detects_immediate_changes_binary_and_deletion() {
        let dir = std::env::temp_dir().join(format!("orch-api-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(dir.join("memory")).unwrap();
        fs::create_dir(dir.join("sessions")).unwrap();
        fs::write(dir.join("PROFILE.md"), "initial").unwrap();
        let meta = ApiSyncMeta {
            owner: "example".into(), repo: "fixture".into(), branch: "main".into(),
            baseline: snapshot(&dir).unwrap(),
            rows: record_baselines(&dir),
        };
        fs::write(dir.join(".orchroam-api-sync.json"), serde_json::to_vec(&meta).unwrap()).unwrap();
        assert!(api_changes(&dir).unwrap().is_empty());
        fs::write(dir.join("memory/.mem.lock"), "").unwrap();
        fs::write(dir.join("memory/procedures.jsonl"), "one").unwrap();
        fs::write(dir.join("memory/evolution_queue.jsonl"), "two").unwrap();
        fs::write(dir.join("sessions/one.gz"), [0, 255, 1]).unwrap();
        fs::remove_file(dir.join("PROFILE.md")).unwrap();
        assert_eq!(api_changes(&dir).unwrap(), vec![
            "PROFILE.md", "memory/evolution_queue.jsonl", "memory/procedures.jsonl", "sessions/one.gz"
        ]);
        assert!(push_memory_via_api(&dir, "test").unwrap_err().contains("PROFILE.md"));
        assert_eq!(api_changes(&dir).unwrap().len(), 4);
        fs::remove_dir_all(dir).unwrap();
    }
}

#[cfg(test)]
mod api_merge_tests {
    use super::*;
    use std::cell::RefCell;

    #[test]
    fn api_download_retains_local_edits_and_stops_on_conflict() {
        let root = std::env::temp_dir().join(crate::jobs::gen_id("download"));
        let remote = root.join("other");
        fs::create_dir_all(&remote).unwrap();
        let meta = |p: &Path| ApiSyncMeta {owner:"test".into(),repo:"demo".into(),
            branch:"main".into(),baseline:snapshot(p).unwrap(),rows:Default::default()};
        let initial = meta(&root);
        fs::write(root.join("PROJECT.md"), "ours").unwrap();
        fs::write(remote.join("PROJECT.md"), "theirs").unwrap();
        fs::write(remote.join("PROFILE.md"), "new").unwrap();
        assert!(install_remote(&root,&remote,initial.clone(),meta(&remote)).is_err());
        assert!(!root.join("PROFILE.md").exists());
        fs::remove_file(remote.join("PROJECT.md")).unwrap();
        install_remote(&root,&remote,initial,meta(&remote)).unwrap();
        assert_eq!(fs::read_to_string(root.join("PROFILE.md")).unwrap(),"new");
        assert_eq!(fs::read_to_string(root.join("PROJECT.md")).unwrap(),"ours");
        assert_eq!(api_changes(&root).unwrap(),["PROJECT.md"]);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn api_merges_by_id_rechecks_then_refreshes_local_baseline() {
        let dir = std::env::temp_dir().join(format!("orch-api-merge-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(dir.join("memory")).unwrap();
        let rel = "memory/decisions.jsonl";
        let file = dir.join(rel);
        let original = "{\"id\":\"a\"}\n";
        fs::write(&file, original).unwrap();
        let meta = ApiSyncMeta {
            owner: "fixture".into(), repo: "test".into(), branch: "main".into(),
            baseline: snapshot(&dir).unwrap(), rows: record_baselines(&dir),
        };
        fs::write(dir.join(".orchroam-api-sync.json"), serde_json::to_vec(&meta).unwrap()).unwrap();
        let local = "{\"id\":\"a\",\"status\":\"archived\"}\n";
        fs::write(&file, local).unwrap();
        let remote = RefCell::new(format!("{original}{{\"id\":\"b\"}}\n").into_bytes());
        let fetch = |_: &ApiSyncMeta, _: &str| Ok(Some((remote.borrow().clone(), "sha".into())));
        let mut writes = 0;
        sync_api_files(&dir, fetch, |_, path, body, sha| {
            assert_eq!(path, rel);
            assert_eq!(sha, Some("sha"));
            assert_eq!(fs::read_to_string(&file).unwrap(), local);
            *remote.borrow_mut() = body.to_vec();
            writes += 1;
            Ok(())
        }).unwrap();
        assert_eq!(writes, 1);
        assert_eq!(fs::read(&file).unwrap(), *remote.borrow());
        assert_eq!(fs::read_to_string(&file).unwrap(), format!("{local}{{\"id\":\"b\"}}\n"));
        assert!(api_changes(&dir).unwrap().is_empty());
        assert_eq!(load_meta(&dir).unwrap().rows[rel].len(), 2);
        fs::write(&file, local).unwrap();
        *remote.borrow_mut() = format!("{local}{{\"id\":\"b\",\"hits\":1}}\n").into_bytes();
        assert!(sync_api_files(&dir, fetch, |_, _, _, _| panic!("delete/edit conflict")).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), local);
        fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn edit_during_upload_is_never_replaced_by_readback() {
        let dir = std::env::temp_dir().join(format!("orch-api-race-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        fs::create_dir(dir.join("memory")).unwrap();
        let meta = ApiSyncMeta {
            owner: "fixture".into(), repo: "test".into(), branch: "main".into(),
            baseline: snapshot(&dir).unwrap(), rows: record_baselines(&dir),
        };
        fs::write(dir.join(".orchroam-api-sync.json"), serde_json::to_vec(&meta).unwrap()).unwrap();
        let rel = "memory/procedures.jsonl";
        let file = dir.join(rel);
        fs::write(&file, r#"{"id":"local"}"#).unwrap();
        let latest = "{\"id\":\"local\"}\n{\"id\":\"late\"}\n";
        let remote = RefCell::new(br#"{"id":"remote"}"#.to_vec());
        let result = sync_api_files(&dir,
            |_, _| Ok(Some((remote.borrow().clone(), "sha".into()))),
            |_, _, body, _| {
                *remote.borrow_mut() = body.to_vec();
                fs::write(&file, latest).unwrap();
                Ok(())
            });
        assert!(result.unwrap_err().contains("同步期间"));
        assert_eq!(fs::read_to_string(&file).unwrap(), latest);
        assert_eq!(api_changes(&dir).unwrap(), vec![rel]);
        fs::remove_dir_all(&dir).unwrap();
    }
}
