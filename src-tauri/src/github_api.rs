use crate::memory_store;
use crate::roam_ops::parse_repo_name;
use base64::engine::general_purpose::STANDARD as B64;
use base64::Engine;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::fs;
use std::path::Path;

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
