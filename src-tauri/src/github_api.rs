use crate::memory_store;
use crate::roam_ops::parse_repo_name;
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

/// Download all text files from a GitHub repo via REST API (zero `git` binary needed!).
pub fn download_repo_via_api(repo_url: &str, token: &str, dest_dir: &Path) -> Result<ApiSyncMeta, String> {
    let (owner, repo) = split_owner_repo(repo_url)?;
    let (_, branch) = check_repo_via_api(repo_url, Some(token))?;
    let tree_url = format!(
        "https://api.github.com/repos/{}/{}/git/trees/{}?recursive=1",
        owner, repo, branch
    );
    let tree_val = api_get_json(&tree_url, Some(token))?;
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
        let Some(blob_url) = item.get("url").and_then(|v| v.as_str()) else {
            continue;
        };
        // Skip binary/large files > 1MB
        if item.get("size").and_then(|v| v.as_u64()).unwrap_or(0) > 1_000_000 {
            continue;
        }
        let blob = api_get_json(blob_url, Some(token))?;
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
    };
    let meta_txt = serde_json::to_string_pretty(&meta).map_err(|e| e.to_string())?;
    fs::write(dest_dir.join(".orchroam-api-sync.json"), meta_txt).map_err(|e| e.to_string())?;
    Ok(meta)
}

fn fetch_file_content_and_sha(
    meta: &ApiSyncMeta,
    rel_path: &str,
    token: &str,
) -> Result<Option<(String, String)>, String> {
    let url = format!(
        "https://api.github.com/repos/{}/{}/contents/{}?ref={}",
        meta.owner, meta.repo, rel_path, meta.branch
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
            let bytes = B64.decode(b64.as_bytes()).unwrap_or_default();
            let text = String::from_utf8_lossy(&bytes).to_string();
            Ok(Some((text, sha)))
        }
        Err(ureq::Error::Status(404, _)) => Ok(None),
        Err(e) => Err(friendly_http_err(e)),
    }
}

fn put_file_via_api(
    meta: &ApiSyncMeta,
    rel_path: &str,
    content: &str,
    sha: Option<&str>,
    token: &str,
) -> Result<(), String> {
    let url = format!(
        "https://api.github.com/repos/{}/{}/contents/{}",
        meta.owner, meta.repo, rel_path
    );
    let mut body = json!({
        "message": format!("chore(memory): sync {} via OrchRoam (API)", rel_path),
        "content": B64.encode(content.as_bytes()),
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

/// Conflict-free push of memory files via GitHub REST API (zero `git` binary needed!).
pub fn push_memory_via_api(orch_dir: &Path, token: &str) -> Result<usize, String> {
    let meta_raw = fs::read_to_string(orch_dir.join(".orchroam-api-sync.json"))
        .map_err(|_| "缺少 API 同步元数据".to_string())?;
    let meta: ApiSyncMeta = serde_json::from_str(&meta_raw).map_err(|e| e.to_string())?;

    // Semantically merge local events with remote events.jsonl before pushing
    let local_events =
        memory_store::read_events_raw(&orch_dir.join("memory/events.jsonl")).unwrap_or_default();
    if let Some((remote_txt, _)) = fetch_file_content_and_sha(&meta, "memory/events.jsonl", token)? {
        let _ = fs::write(orch_dir.join("memory/events.jsonl"), remote_txt);
    }
    let _ = memory_store::semantic_merge_events(orch_dir, &local_events)?;

    let local_decisions: Vec<String> = fs::read_to_string(orch_dir.join("memory/decisions.jsonl"))
        .unwrap_or_default()
        .lines()
        .map(|l| l.trim().to_string())
        .filter(|l| !l.is_empty())
        .collect();
    if let Some((remote_dec, _)) = fetch_file_content_and_sha(&meta, "memory/decisions.jsonl", token)? {
        let _ = fs::write(orch_dir.join("memory/decisions.jsonl"), remote_dec);
    }
    let _ = memory_store::semantic_merge_decisions(orch_dir, &local_decisions)?;

    let mut uploaded = 0usize;
    for rel in [
        "capsule.json",
        "orchestration.json",
        "memory/events.jsonl",
        "memory/habits.md",
        "memory/decisions.jsonl",
        "memory/api_vault.enc",
        "evolution/changelog.md",
    ] {
        let local_p = orch_dir.join(rel);
        if !local_p.is_file() {
            continue;
        }
        let local_txt = fs::read_to_string(&local_p).unwrap_or_default();
        let remote = fetch_file_content_and_sha(&meta, rel, token)?;
        if let Some((ref r_txt, ref sha)) = remote {
            if r_txt.trim() == local_txt.trim() {
                continue;
            }
            put_file_via_api(&meta, rel, &local_txt, Some(sha), token)?;
        } else {
            put_file_via_api(&meta, rel, &local_txt, None, token)?;
        }
        uploaded += 1;
    }
    Ok(uploaded)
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

pub fn list_user_orchestrator_repos(token: &str) -> Result<(String, Vec<DiscoveredRepo>), String> {
    let username = fetch_github_username(token)?;
    let val = api_get_json(
        "https://api.github.com/user/repos?per_page=100&sort=updated&affiliation=owner",
        Some(token),
    )?;
    let arr = val.as_array().ok_or_else(|| "无法读取仓库列表".to_string())?;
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

        let is_orch = lower == "orchestrator"
            || lower.contains("orchestrator")
            || lower.starts_with("orch-")
            || lower.starts_with("orch_")
            || topics.iter().any(|t| t == "orch-capsule" || t == "personal-orchestrator");

        if !is_orch {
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
    Ok((username, out))
}

/// One-click create a brand-new private Orchestrator repo directly from Qiuses/orchestrator-template!
pub fn create_capsule_from_template(token: &str, repo_name: &str) -> Result<DiscoveredRepo, String> {
    let clean_name = repo_name.trim();
    if clean_name.is_empty() {
        return Err("仓库名称不能为空".to_string());
    }
    let body = json!({
        "name": clean_name,
        "description": "Private Personal Agent Orchestrator capsule created via OrchRoam",
        "private": true,
        "include_all_branches": false
    });
    let resp = ureq::post("https://api.github.com/repos/Qiuses/orchestrator-template/generate")
        .set("User-Agent", "OrchRoam/3.0")
        .set("Accept", "application/vnd.github+json")
        .set("Authorization", &format!("Bearer {}", token.trim()))
        .send_json(body)
        .map_err(friendly_http_err)?
        .into_json::<Value>()
        .map_err(|e| format!("解析新建仓库响应失败: {}", e))?;

    let name = resp.get("name").and_then(|v| v.as_str()).unwrap_or(clean_name).to_string();
    Ok(DiscoveredRepo {
        full_name: resp.get("full_name").and_then(|v| v.as_str()).unwrap_or(&name).to_string(),
        slug: derive_capsule_slug(&name),
        name,
        clone_url: resp.get("clone_url").and_then(|v| v.as_str()).unwrap_or("").to_string(),
        private: resp.get("private").and_then(|v| v.as_bool()).unwrap_or(true),
        default_branch: resp.get("default_branch").and_then(|v| v.as_str()).unwrap_or("main").to_string(),
        updated_at: resp.get("updated_at").and_then(|v| v.as_str()).unwrap_or("").to_string(),
    })
}
