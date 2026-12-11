use crate::roam_ops::{format_bytes, home_dir, workbuddy_dir};
use chrono::{DateTime, Local, TimeZone};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::fs;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SessionItem {
    pub id: String,
    pub host: String, // "antigravity" | "codex" | "workbuddy"
    pub scope: String, // "local" | "cloud"
    pub project_name: String,
    pub project_path: String,
    pub title: String,
    pub preview: String,
    pub updated_at_ms: i64,
    pub updated_label: String,
    pub size_bytes: u64,
    pub size_human: String,
    #[serde(default)]
    pub compressed_bytes: u64,
    #[serde(default)]
    pub compressed_human: String,
    pub is_orchestrator: bool,
    pub file_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SyncSessionsResult {
    pub synced_count: usize,
    pub deleted_local_count: usize,
    pub orig_bytes: u64,
    pub compressed_bytes: u64,
    pub saved_percent: u8,
    pub message: String,
}

#[derive(Debug, Default, Serialize, Deserialize)]
struct CloudSessionsIndex {
    sessions: Vec<SessionItem>,
}

fn mod_ms_of(p: &Path) -> i64 {
    p.metadata()
        .ok()
        .and_then(|m| m.modified().ok())
        .and_then(|t| t.duration_since(UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

fn format_ts_label(ms: i64) -> String {
    if ms <= 0 {
        return "-".to_string();
    }
    let secs = ms / 1000;
    if let Some(dt) = Local.timestamp_opt(secs, 0).single() {
        let now: DateTime<Local> = Local::now();
        let diff = now.timestamp() - dt.timestamp();
        if diff < 3600 {
            return format!("{} 分钟前", (diff / 60).max(1));
        } else if diff < 86400 {
            return format!("{} 小时前", diff / 3600);
        } else if diff < 86400 * 7 {
            return format!("{} 天前", diff / 86400);
        }
        return dt.format("%m-%d %H:%M").to_string();
    }
    "-".to_string()
}

fn extract_head_snippet(path: &Path) -> (String, String, bool) {
    // Read at most first 48 KB for snappy scanning
    let Ok(mut f) = fs::File::open(path) else {
        return ("未命名会话".to_string(), String::new(), false);
    };
    let mut buf = vec![0u8; 49152];
    let n = f.read(&mut buf).unwrap_or(0);
    buf.truncate(n);
    let txt = String::from_utf8_lossy(&buf);

    let is_orch = txt.contains("my-orchestrator")
        || txt.contains("orch_bootstrap_context")
        || txt.contains("/orch-")
        || txt.contains("$orch-")
        || txt.contains("/my-orch");

    let mut title = String::new();
    for line in txt.lines().take(30) {
        if let Ok(v) = serde_json::from_str::<Value>(line) {
            if let Some(s) = find_first_user_text(&v) {
                let clean: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
                if clean.chars().count() >= 2 {
                    title = clean.chars().take(70).collect();
                    break;
                }
            }
        }
    }
    if title.is_empty() {
        title = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("会话记录")
            .to_string();
    }
    let preview: String = title.chars().take(120).collect();
    (title, preview, is_orch)
}

fn find_first_user_text(v: &Value) -> Option<String> {
    // Handle common JSONL shapes (Antigravity / Codex / WorkBuddy)
    for key in ["prompt", "content", "text", "message", "title", "user_message"] {
        if let Some(s) = v.get(key).and_then(|x| x.as_str()) {
            let trimmed = s.trim();
            if !trimmed.is_empty() && !trimmed.starts_with('{') && trimmed.len() < 4000 {
                return Some(trimmed.to_string());
            }
        }
    }
    if let Some(payload) = v.get("payload") {
        if let Some(s) = find_first_user_text(payload) {
            return Some(s);
        }
    }
    if let Some(arr) = v.get("content").and_then(|c| c.as_array()) {
        for item in arr {
            if let Some(s) = item.get("text").and_then(|t| t.as_str()) {
                let trimmed = s.trim();
                if !trimmed.is_empty() {
                    return Some(trimmed.to_string());
                }
            }
        }
    }
    None
}

fn collect_jsonl_recursive(dir: &Path, out: &mut Vec<PathBuf>, depth: u8) {
    if depth > 4 || !dir.is_dir() {
        return;
    }
    if let Ok(entries) = fs::read_dir(dir) {
        for e in entries.flatten() {
            let p = e.path();
            if p.is_dir() {
                collect_jsonl_recursive(&p, out, depth + 1);
            } else if matches!(p.extension().and_then(|x| x.to_str()), Some("jsonl") | Some("json")) {
                out.push(p);
            }
        }
    }
}

pub fn list_local_sessions(host_filter: Option<&str>) -> Vec<SessionItem> {
    let mut items = Vec::new();
    let allow = |h: &str| {
        host_filter
            .map(|f| f.is_empty() || f == "all" || f == h)
            .unwrap_or(true)
    };

    // 1. Antigravity
    if allow("antigravity") {
        let brain = home_dir().join(".gemini/antigravity/brain");
        if let Ok(entries) = fs::read_dir(&brain) {
            for e in entries.flatten() {
                let p = e.path();
                if !p.is_dir() {
                    continue;
                }
                let log = p.join(".system_generated/logs/transcript.jsonl");
                if !log.is_file() {
                    continue;
                }
                let id = p.file_name().and_then(|n| n.to_str()).unwrap_or("").to_string();
                let sz = log.metadata().map(|m| m.len()).unwrap_or(0);
                let ms = mod_ms_of(&log);
                let (title, preview, is_orch) = extract_head_snippet(&log);
                items.push(SessionItem {
                    id,
                    host: "antigravity".to_string(),
                    scope: "local".to_string(),
                    project_name: "Antigravity".to_string(),
                    project_path: p.to_string_lossy().to_string(),
                    title,
                    preview,
                    updated_at_ms: ms,
                    updated_label: format_ts_label(ms),
                    size_bytes: sz,
                    size_human: format_bytes(sz),
                    compressed_bytes: 0,
                    compressed_human: String::new(),
                    is_orchestrator: is_orch,
                    file_path: log.to_string_lossy().to_string(),
                });
            }
        }
    }

    // 2. Codex
    if allow("codex") {
        let sessions = home_dir().join(".codex/sessions");
        let mut files = Vec::new();
        collect_jsonl_recursive(&sessions, &mut files, 0);
        for f in files {
            let id = f.file_stem().and_then(|s| s.to_str()).unwrap_or("codex").to_string();
            let sz = f.metadata().map(|m| m.len()).unwrap_or(0);
            let ms = mod_ms_of(&f);
            let (title, preview, is_orch) = extract_head_snippet(&f);
            let parent_name = f
                .parent()
                .and_then(|p| p.file_name())
                .and_then(|n| n.to_str())
                .unwrap_or("Codex")
                .to_string();
            items.push(SessionItem {
                id,
                host: "codex".to_string(),
                scope: "local".to_string(),
                project_name: format!("Codex / {}", parent_name),
                project_path: f.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default(),
                title,
                preview,
                updated_at_ms: ms,
                updated_label: format_ts_label(ms),
                size_bytes: sz,
                size_human: format_bytes(sz),
                compressed_bytes: 0,
                compressed_human: String::new(),
                is_orchestrator: is_orch,
                file_path: f.to_string_lossy().to_string(),
            });
        }
    }

    // 3. WorkBuddy
    if allow("workbuddy") {
        let projects = workbuddy_dir().join("projects");
        if let Ok(proj_entries) = fs::read_dir(&projects) {
            for proj in proj_entries.flatten() {
                let pdir = proj.path();
                if !pdir.is_dir() {
                    continue;
                }
                let pname = pdir.file_name().and_then(|n| n.to_str()).unwrap_or("WorkBuddy").to_string();
                let mut files = Vec::new();
                collect_jsonl_recursive(&pdir, &mut files, 1);
                for f in files {
                    let id = f.file_stem().and_then(|s| s.to_str()).unwrap_or("wb").to_string();
                    let sz = f.metadata().map(|m| m.len()).unwrap_or(0);
                    let ms = mod_ms_of(&f);
                    let (title, preview, is_orch) = extract_head_snippet(&f);
                    items.push(SessionItem {
                        id,
                        host: "workbuddy".to_string(),
                        scope: "local".to_string(),
                        project_name: pname.clone(),
                        project_path: pdir.to_string_lossy().to_string(),
                        title,
                        preview,
                        updated_at_ms: ms,
                        updated_label: format_ts_label(ms),
                        size_bytes: sz,
                        size_human: format_bytes(sz),
                        compressed_bytes: 0,
                        compressed_human: String::new(),
                        is_orchestrator: is_orch,
                        file_path: f.to_string_lossy().to_string(),
                    });
                }
            }
        }
    }

    items.sort_by(|a, b| b.updated_at_ms.cmp(&a.updated_at_ms));
    items.truncate(200);
    items
}

fn slim_json_value(v: &mut Value) {
    match v {
        Value::String(s) => {
            if s.len() > 32_768 {
                let kb = s.len() / 1024;
                *s = format!("[OrchRoam 智能压缩：已省略大块内联数据/图片 {} KB]", kb);
            }
        }
        Value::Array(arr) => {
            for item in arr.iter_mut() {
                slim_json_value(item);
            }
        }
        Value::Object(map) => {
            for (_, val) in map.iter_mut() {
                slim_json_value(val);
            }
        }
        _ => {}
    }
}

/// Optional smart slimming: replaces inline base64 images / >32KB blobs while keeping valid JSONL.
pub fn smart_slim_jsonl(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len().min(65536));
    for line in raw.lines() {
        if line.len() > 49_152 {
            if let Ok(mut v) = serde_json::from_str::<Value>(line) {
                slim_json_value(&mut v);
                if let Ok(s) = serde_json::to_string(&v) {
                    out.push_str(&s);
                    out.push('\n');
                    continue;
                }
            }
        }
        out.push_str(line);
        out.push('\n');
    }
    out
}

pub fn gzip_bytes(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut enc = GzEncoder::new(Vec::new(), Compression::default());
    enc.write_all(data).map_err(|e| e.to_string())?;
    enc.finish().map_err(|e| e.to_string())
}

pub fn gunzip_bytes(data: &[u8]) -> Result<Vec<u8>, String> {
    let mut dec = GzDecoder::new(data);
    let mut out = Vec::new();
    dec.read_to_end(&mut out).map_err(|e| format!("解压失败: {}", e))?;
    Ok(out)
}

fn cloud_sessions_dir(capsule_dir: &Path) -> PathBuf {
    capsule_dir.join("sessions")
}

fn load_cloud_index(capsule_dir: &Path) -> CloudSessionsIndex {
    let p = cloud_sessions_dir(capsule_dir).join("index.json");
    fs::read_to_string(&p)
        .ok()
        .and_then(|s| serde_json::from_str(&s).ok())
        .unwrap_or_default()
}

fn save_cloud_index(capsule_dir: &Path, idx: &CloudSessionsIndex) -> Result<(), String> {
    let dir = cloud_sessions_dir(capsule_dir);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let body = serde_json::to_string_pretty(idx).map_err(|e| e.to_string())? + "\n";
    fs::write(dir.join("index.json"), body).map_err(|e| e.to_string())
}

pub fn list_cloud_sessions(capsule_dir: &Path) -> Vec<SessionItem> {
    let mut idx = load_cloud_index(capsule_dir);
    for s in &mut idx.sessions {
        s.scope = "cloud".to_string();
        s.updated_label = format_ts_label(s.updated_at_ms);
    }
    idx.sessions.sort_by(|a, b| b.updated_at_ms.cmp(&a.updated_at_ms));
    idx.sessions
}

pub fn sync_sessions_to_cloud(
    capsule_dir: &Path,
    targets: &[(String, String, String, String)], // (id, host, file_path, project_name)
    smart_slim: bool,
    delete_local: bool,
) -> Result<SyncSessionsResult, String> {
    if targets.is_empty() {
        return Err("请至少勾选一条本地会话".to_string());
    }
    let mut idx = load_cloud_index(capsule_dir);
    let mut synced = 0usize;
    let mut deleted = 0usize;
    let mut total_orig = 0u64;
    let mut total_comp = 0u64;

    for (id, host, file_path, project_name) in targets {
        let src = Path::new(file_path);
        if !src.is_file() {
            continue;
        }
        let raw_bytes = fs::read(src).map_err(|e| format!("读取会话失败: {}", e))?;
        let orig_len = raw_bytes.len() as u64;
        total_orig += orig_len;

        let to_compress = if smart_slim {
            let txt = String::from_utf8_lossy(&raw_bytes);
            smart_slim_jsonl(&txt).into_bytes()
        } else {
            raw_bytes
        };

        let gz = gzip_bytes(&to_compress)?;
        let comp_len = gz.len() as u64;
        total_comp += comp_len;

        let host_dir = cloud_sessions_dir(capsule_dir).join(host);
        fs::create_dir_all(&host_dir).map_err(|e| e.to_string())?;
        let dst = host_dir.join(format!("{}.jsonl.gz", id));
        fs::write(&dst, &gz).map_err(|e| format!("写入云端压缩会话失败: {}", e))?;

        let (title, preview, is_orch) = extract_head_snippet(src);
        let ms = mod_ms_of(src);
        let item = SessionItem {
            id: id.clone(),
            host: host.clone(),
            scope: "cloud".to_string(),
            project_name: project_name.clone(),
            project_path: dst.to_string_lossy().to_string(),
            title,
            preview,
            updated_at_ms: ms,
            updated_label: format_ts_label(ms),
            size_bytes: orig_len,
            size_human: format_bytes(orig_len),
            compressed_bytes: comp_len,
            compressed_human: format_bytes(comp_len),
            is_orchestrator: is_orch,
            file_path: dst.to_string_lossy().to_string(),
        };

        if let Some(pos) = idx.sessions.iter().position(|x| x.id == *id && x.host == *host) {
            idx.sessions[pos] = item;
        } else {
            idx.sessions.push(item);
        }
        synced += 1;

        if delete_local && delete_local_session(host, file_path).is_ok() {
            deleted += 1;
        }
    }

    save_cloud_index(capsule_dir, &idx)?;
    let saved_pct = if total_orig > 0 && total_orig > total_comp {
        (((total_orig - total_comp) * 100) / total_orig).min(99) as u8
    } else {
        0
    };
    let msg = format!(
        "已压缩同步 {} 条会话到云端仓库（{} → {}，节省 {}%{}）",
        synced,
        format_bytes(total_orig),
        format_bytes(total_comp),
        saved_pct,
        if deleted > 0 { format!("，并已删除 {} 条本地记录", deleted) } else { String::new() }
    );
    Ok(SyncSessionsResult {
        synced_count: synced,
        deleted_local_count: deleted,
        orig_bytes: total_orig,
        compressed_bytes: total_comp,
        saved_percent: saved_pct,
        message: msg,
    })
}

pub fn restore_cloud_session_to_local(capsule_dir: &Path, host: &str, id: &str) -> Result<String, String> {
    let gz_path = cloud_sessions_dir(capsule_dir)
        .join(host)
        .join(format!("{}.jsonl.gz", id));
    let gz = fs::read(&gz_path).map_err(|e| format!("读取云端压缩会话失败: {}", e))?;
    let raw = gunzip_bytes(&gz)?;

    let dst = match host {
        "antigravity" => {
            let p = home_dir()
                .join(".gemini/antigravity/brain")
                .join(id)
                .join(".system_generated/logs/transcript.jsonl");
            if let Some(par) = p.parent() {
                fs::create_dir_all(par).map_err(|e| e.to_string())?;
            }
            p
        }
        "codex" => {
            let dir = home_dir().join(".codex/sessions/orch-restored");
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            dir.join(format!("{}.jsonl", id))
        }
        "workbuddy" => {
            let dir = workbuddy_dir().join("projects/orch-restored");
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            dir.join(format!("{}.jsonl", id))
        }
        _ => return Err(format!("不支持还原到宿主 {}", host)),
    };
    fs::write(&dst, &raw).map_err(|e| format!("写入本地会话失败: {}", e))?;
    Ok(format!("已无损解压并还原到 {} 本地目录：{}", host, dst.display()))
}

pub fn preview_session(scope: &str, file_path: &str) -> Result<String, String> {
    let p = Path::new(file_path);
    let raw = if scope == "cloud" || file_path.ends_with(".gz") {
        let gz = fs::read(p).map_err(|e| format!("读取压缩文件失败: {}", e))?;
        String::from_utf8_lossy(&gunzip_bytes(&gz)?).to_string()
    } else {
        fs::read_to_string(p).map_err(|e| format!("读取文件失败: {}", e))?
    };

    let mut lines_out = Vec::new();
    for line in raw.lines().take(60) {
        if let Ok(v) = serde_json::from_str::<Value>(line) {
            if let Some(s) = find_first_user_text(&v) {
                let role = v
                    .get("role")
                    .or_else(|| v.get("type"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("msg");
                lines_out.push(format!("[{}] {}", role, s.chars().take(280).collect::<String>()));
            }
        }
        if lines_out.len() >= 18 {
            break;
        }
    }
    if lines_out.is_empty() {
        Ok(raw.chars().take(1800).collect())
    } else {
        Ok(lines_out.join("\n\n"))
    }
}

pub fn delete_local_session(host: &str, file_path: &str) -> Result<String, String> {
    let p = Path::new(file_path);
    if host == "antigravity" {
        // transcript.jsonl lives in <brain>/<id>/.system_generated/logs/transcript.jsonl
        if let Some(conv_dir) = p.parent().and_then(|x| x.parent()).and_then(|x| x.parent()) {
            if conv_dir.starts_with(home_dir().join(".gemini/antigravity/brain")) {
                fs::remove_dir_all(conv_dir).map_err(|e| e.to_string())?;
                return Ok("已删除本地 Antigravity 会话".to_string());
            }
        }
    }
    if p.is_file() {
        fs::remove_file(p).map_err(|e| e.to_string())?;
    }
    Ok(format!("已删除本地 {} 会话", host))
}

pub fn delete_cloud_session(capsule_dir: &Path, host: &str, id: &str) -> Result<String, String> {
    let gz_path = cloud_sessions_dir(capsule_dir)
        .join(host)
        .join(format!("{}.jsonl.gz", id));
    if gz_path.is_file() {
        let _ = fs::remove_file(&gz_path);
    }
    let mut idx = load_cloud_index(capsule_dir);
    idx.sessions.retain(|x| !(x.id == id && x.host == host));
    save_cloud_index(capsule_dir, &idx)?;
    Ok("已从云端仓库删除该会话".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_gzip_and_smart_slim() {
        let big_img = "A".repeat(80_000);
        let raw = format!(
            "{{\"role\":\"user\",\"content\":\"hello world\"}}\n{{\"role\":\"assistant\",\"image\":\"{}\"}}\n",
            big_img
        );
        let slim = smart_slim_jsonl(&raw);
        assert!(slim.len() < 500, "slimmed length was {}", slim.len());
        assert!(slim.contains("hello world"));
        assert!(slim.contains("已省略大块内联数据/图片"));

        let gz = gzip_bytes(raw.as_bytes()).unwrap();
        let back = gunzip_bytes(&gz).unwrap();
        assert_eq!(back, raw.as_bytes());
    }
}
