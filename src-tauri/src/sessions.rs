use crate::roam_ops::{format_bytes, home_dir, workbuddy_dir};
use chrono::{DateTime, Local, TimeZone};
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use flate2::Compression;
use rusqlite::{Connection, OpenFlags};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap};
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
        return dt.format("%-m月%-d日").to_string();
    }
    "-".to_string()
}

fn percent_decode(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Ok(hex_str) = std::str::from_utf8(&bytes[i + 1..i + 3]) {
                if let Ok(v) = u8::from_str_radix(hex_str, 16) {
                    out.push(v);
                    i += 3;
                    continue;
                }
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).to_string()
}

fn normalize_project_path(raw: &str) -> (String, String) {
    let mut cleaned = raw.trim().to_string();
    if cleaned.is_empty() {
        return ("未知目录".to_string(), String::new());
    }
    // workspace_uris may be JSON array or comma/newline separated file:// URIs
    if cleaned.starts_with('[') {
        if let Ok(arr) = serde_json::from_str::<Vec<String>>(&cleaned) {
            cleaned = arr.into_iter().next().unwrap_or_default();
        }
    } else if let Some(first) = cleaned.split(&[',', '\n', ';'][..]).next() {
        cleaned = first.trim().to_string();
    }
    if let Some(rest) = cleaned.strip_prefix("file://") {
        cleaned = percent_decode(rest);
    }
    let cleaned = cleaned.trim_end_matches('/').to_string();
    if cleaned.is_empty() {
        return ("未知目录".to_string(), String::new());
    }
    let home_str = home_dir().to_string_lossy().trim_end_matches('/').to_string();
    let display_path = if cleaned == home_str {
        "~".to_string()
    } else if let Some(sub) = cleaned.strip_prefix(&format!("{}/", home_str)) {
        format!("~/{}", sub)
    } else {
        cleaned.clone()
    };
    let name = if cleaned == "/" {
        "/".to_string()
    } else {
        Path::new(&cleaned)
            .file_name()
            .and_then(|n| n.to_str())
            .filter(|s| !s.is_empty())
            .unwrap_or(&display_path)
            .to_string()
    };
    (name, display_path)
}

fn parse_iso_to_ms(s: &str) -> i64 {
    let trimmed = s.trim();
    if trimmed.is_empty() {
        return 0;
    }
    if let Ok(dt) = DateTime::parse_from_rfc3339(trimmed) {
        return dt.timestamp_millis();
    }
    let normalized = trimmed.replacen(' ', "T", 1);
    if let Ok(dt) = DateTime::parse_from_rfc3339(&normalized) {
        return dt.timestamp_millis();
    }
    if let Ok(n) = trimmed.parse::<i64>() {
        return if n > 10_000_000_000 { n } else { n * 1000 };
    }
    0
}

fn extract_codex_meta(path: &Path) -> (String, String, String, String, bool) {
    let Ok(mut f) = fs::File::open(path) else {
        return ("未知目录".to_string(), String::new(), "未命名会话".to_string(), String::new(), false);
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

    let mut cwd = String::new();
    let mut title = String::new();
    for line in txt.lines().take(40) {
        if let Ok(v) = serde_json::from_str::<Value>(line) {
            if cwd.is_empty() {
                if let Some(c) = v
                    .get("payload")
                    .and_then(|p| p.get("cwd"))
                    .and_then(|x| x.as_str())
                    .or_else(|| v.get("cwd").and_then(|x| x.as_str()))
                {
                    cwd = c.to_string();
                }
            }
            if title.is_empty() {
                let role = v
                    .get("payload")
                    .and_then(|p| p.get("role"))
                    .and_then(|x| x.as_str())
                    .or_else(|| v.get("role").and_then(|x| x.as_str()))
                    .unwrap_or("");
                if role == "user" || v.get("type").and_then(|t| t.as_str()) == Some("event_msg") {
                    if let Some(s) = find_first_user_text(&v) {
                        let clean: String = s.split_whitespace().collect::<Vec<_>>().join(" ");
                        if clean.chars().count() >= 2 && !clean.starts_with('<') {
                            title = clean.chars().take(72).collect();
                        }
                    }
                }
            }
            if !cwd.is_empty() && !title.is_empty() {
                break;
            }
        }
    }
    if title.is_empty() {
        let (t, _, _) = extract_head_snippet(path);
        title = t;
    }
    let (pname, ppath) = normalize_project_path(&cwd);
    let preview: String = title.chars().take(120).collect();
    (pname, ppath, title, preview, is_orch)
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

    // 1. Antigravity — read native SQLite conversation_summaries.db first for exact titles & workspace hierarchy
    if allow("antigravity") {
        let agy_root = home_dir().join(".gemini/antigravity");
        let db_path = agy_root.join("conversation_summaries.db");
        let mut loaded_from_db = false;
        if db_path.is_file() {
            if let Ok(conn) = Connection::open_with_flags(
                &db_path,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            ) {
                let sql = "SELECT conversation_id, title, preview, workspace_uris, last_modified_time FROM conversation_summaries WHERE nesting_depth = 0 ORDER BY last_modified_time DESC LIMIT 500";
                if let Ok(mut stmt) = conn.prepare(sql) {
                    if let Ok(rows) = stmt.query_map([], |row| {
                        Ok((
                            row.get::<_, String>(0).unwrap_or_default(),
                            row.get::<_, String>(1).unwrap_or_default(),
                            row.get::<_, String>(2).unwrap_or_default(),
                            row.get::<_, String>(3).unwrap_or_default(),
                            row.get::<_, String>(4).unwrap_or_default(),
                        ))
                    }) {
                        loaded_from_db = true;
                        for r in rows.flatten() {
                            let (cid, raw_title, raw_preview, ws_uris, ts_str) = r;
                            if cid.is_empty() {
                                continue;
                            }
                            let transcript = agy_root
                                .join("brain")
                                .join(&cid)
                                .join(".system_generated/logs/transcript.jsonl");
                            let conv_db = agy_root.join("conversations").join(format!("{}.db", cid));
                            let file_path = if transcript.is_file() {
                                transcript.clone()
                            } else if conv_db.is_file() {
                                conv_db
                            } else {
                                transcript.clone()
                            };
                            let sz = file_path.metadata().map(|m| m.len()).unwrap_or(0);
                            let mut ms = parse_iso_to_ms(&ts_str);
                            if ms == 0 {
                                ms = mod_ms_of(&file_path);
                            }
                            let (project_name, project_path) = normalize_project_path(&ws_uris);
                            let title = if !raw_title.trim().is_empty() {
                                raw_title.trim().to_string()
                            } else if !raw_preview.trim().is_empty() {
                                raw_preview.trim().chars().take(72).collect()
                            } else {
                                cid.clone()
                            };
                            let preview = if !raw_preview.trim().is_empty() {
                                raw_preview.trim().chars().take(120).collect()
                            } else {
                                title.clone()
                            };
                            let is_orch = title.contains("orch")
                                || title.contains("Orchestrator")
                                || preview.contains("my-orchestrator")
                                || preview.contains("/orch-");
                            items.push(SessionItem {
                                id: cid,
                                host: "antigravity".to_string(),
                                scope: "local".to_string(),
                                project_name,
                                project_path,
                                title,
                                preview,
                                updated_at_ms: ms,
                                updated_label: format_ts_label(ms),
                                size_bytes: sz,
                                size_human: format_bytes(sz),
                                compressed_bytes: 0,
                                compressed_human: String::new(),
                                is_orchestrator: is_orch,
                                file_path: file_path.to_string_lossy().to_string(),
                            });
                        }
                    }
                }
            }
        }
        if !loaded_from_db {
            let brain = agy_root.join("brain");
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
                        project_name: "未知目录".to_string(),
                        project_path: String::new(),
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
    }

    // 2. Codex — parse real cwd from session_meta + first user message
    if allow("codex") {
        let sessions = home_dir().join(".codex/sessions");
        let mut files = Vec::new();
        collect_jsonl_recursive(&sessions, &mut files, 0);
        for f in files {
            let id = f.file_stem().and_then(|s| s.to_str()).unwrap_or("codex").to_string();
            let sz = f.metadata().map(|m| m.len()).unwrap_or(0);
            let ms = mod_ms_of(&f);
            let (project_name, project_path, title, preview, is_orch) = extract_codex_meta(&f);
            items.push(SessionItem {
                id,
                host: "codex".to_string(),
                scope: "local".to_string(),
                project_name,
                project_path,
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

    // 3. WorkBuddy — read native SQLite workbuddy.db sessions table + map local jsonl files
    if allow("workbuddy") {
        let mut file_map: HashMap<String, PathBuf> = HashMap::new();
        let mut all_wb_files = Vec::new();
        collect_jsonl_recursive(&workbuddy_dir().join("projects"), &mut all_wb_files, 2);
        collect_jsonl_recursive(
            &workbuddy_dir().join("space-history/conversations"),
            &mut all_wb_files,
            2,
        );
        for f in &all_wb_files {
            if let Some(stem) = f.file_stem().and_then(|s| s.to_str()) {
                file_map.insert(stem.to_string(), f.clone());
            }
        }

        let wb_db = workbuddy_dir().join("workbuddy.db");
        let mut loaded_from_db = false;
        if wb_db.is_file() {
            if let Ok(conn) = Connection::open_with_flags(
                &wb_db,
                OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
            ) {
                let sql = "SELECT id, cwd, COALESCE(NULLIF(custom_title,''), title, ''), COALESCE(last_activity_at, updated_at, created_at) FROM sessions WHERE deleted_at IS NULL ORDER BY COALESCE(last_activity_at, updated_at, created_at) DESC LIMIT 500";
                if let Ok(mut stmt) = conn.prepare(sql) {
                    if let Ok(rows) = stmt.query_map([], |row| {
                        Ok((
                            row.get::<_, String>(0).unwrap_or_default(),
                            row.get::<_, String>(1).unwrap_or_default(),
                            row.get::<_, String>(2).unwrap_or_default(),
                            row.get::<_, i64>(3).unwrap_or(0),
                        ))
                    }) {
                        loaded_from_db = true;
                        for r in rows.flatten() {
                            let (sid, cwd, raw_title, raw_ts) = r;
                            if sid.is_empty() {
                                continue;
                            }
                            let ms = if raw_ts > 10_000_000_000 { raw_ts } else { raw_ts * 1000 };
                            let (project_name, project_path) = normalize_project_path(&cwd);
                            let matched_file = file_map.get(&sid).cloned();
                            let sz = matched_file
                                .as_ref()
                                .and_then(|p| p.metadata().ok())
                                .map(|m| m.len())
                                .unwrap_or(0);
                            let title = if !raw_title.trim().is_empty() {
                                raw_title.trim().to_string()
                            } else if let Some(ref mf) = matched_file {
                                extract_head_snippet(mf).0
                            } else {
                                sid.clone()
                            };
                            let is_orch = title.contains("orch")
                                || title.contains("Orchestrator")
                                || project_path.contains("Orchestrator");
                            items.push(SessionItem {
                                id: sid,
                                host: "workbuddy".to_string(),
                                scope: "local".to_string(),
                                project_name,
                                project_path,
                                title: title.clone(),
                                preview: title,
                                updated_at_ms: ms,
                                updated_label: format_ts_label(ms),
                                size_bytes: sz,
                                size_human: format_bytes(sz),
                                compressed_bytes: 0,
                                compressed_human: String::new(),
                                is_orchestrator: is_orch,
                                file_path: matched_file
                                    .map(|p| p.to_string_lossy().to_string())
                                    .unwrap_or_default(),
                            });
                        }
                    }
                }
            }
        }
        if !loaded_from_db {
            for f in all_wb_files {
                let id = f.file_stem().and_then(|s| s.to_str()).unwrap_or("wb").to_string();
                let sz = f.metadata().map(|m| m.len()).unwrap_or(0);
                let ms = mod_ms_of(&f);
                let (title, preview, is_orch) = extract_head_snippet(&f);
                let pname = f
                    .parent()
                    .and_then(|p| p.file_name())
                    .and_then(|n| n.to_str())
                    .unwrap_or("WorkBuddy")
                    .to_string();
                items.push(SessionItem {
                    id,
                    host: "workbuddy".to_string(),
                    scope: "local".to_string(),
                    project_name: pname,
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
    }

    items.sort_by(|a, b| b.updated_at_ms.cmp(&a.updated_at_ms));
    items.truncate(500);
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

fn load_cloud_index(dir: &Path) -> Result<CloudSessionsIndex, String> {
    let p = cloud_sessions_dir(dir).join("index.json");
    match fs::read(&p) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(Default::default()),
        Err(e) => Err(e.to_string()),
        Ok(raw) => serde_json::from_slice(&raw).map_err(|_| "会话索引无法解析，已停止覆盖。".into()),
    }
}

fn archive_path(root: &Path, host: &str, id: &str) -> Result<PathBuf, String> {
    if !matches!(host, "codex" | "workbuddy" | "antigravity") || id.is_empty()
        || id.contains(['/', '\\', ':']) || matches!(id, "." | "..") {
        return Err("会话标识无效".into());
    }
    let base = cloud_sessions_dir(root);
    let path = base.join(host).join(format!("{id}.jsonl.gz"));
    if base.is_symlink() || base.join(host).is_symlink() || path.is_symlink() {
        return Err("请检查会话归档目录".into());
    }
    Ok(path)
}

/// A session is addressed by (host,id), independently of the device it came from.
pub fn merge_index(base: &str, local: &str, remote: &str) -> Result<String, String> {
    fn rows(text: &str) -> Result<BTreeMap<(String,String),Value>, String> {
        if text.is_empty() { return Ok(BTreeMap::new()); }
        let mut doc: Value = serde_json::from_str(text).map_err(|_| "会话索引损坏")?;
        let mut map = BTreeMap::new();
        for row in doc["sessions"].as_array_mut().ok_or("缺少会话列表")? {
            let key = (row["host"].as_str().ok_or("缺少宿主")?.to_owned(),
                       row["id"].as_str().ok_or("缺少会话编号")?.to_owned());
            row["file_path"] = Value::from("");
            row["project_path"] = Value::from("");
            if map.insert(key, row.take()).is_some() { return Err("重复的会话标识".into()); }
        }
        Ok(map)
    }
    let (b,l,r) = (rows(base)?, rows(local)?, rows(remote)?);
    let mut merged = Vec::new();
    for key in b.keys().chain(l.keys()).chain(r.keys()).collect::<BTreeSet<_>>() {
        let (before, left, right) = (b.get(key), l.get(key), r.get(key));
        let chosen = if left == right || right == before { left }
            else if left == before { right }
            else { return Err("同一条会话在两端都有修改，已保留两份记录。".into()); };
        if let Some(row) = chosen { merged.push(row); }
    }
    Ok(serde_json::to_string_pretty(&serde_json::json!({"sessions":merged})).unwrap() + "\n")
}

pub(crate) fn dialogue_path(data: &[u8]) -> String {
    let key = crate::sync_guard::digest(data).replace('/', "_").replace('+', "-");
    format!("conversations/chatgpt/{}.md", &key[..24])
}

pub fn import_dialogue(dir: &Path, content: &str) -> Result<String, String> {
    let data = content.as_bytes();
    if content.trim().is_empty() || data.len() > 8_000_000 {
        return Err("请选择一段非空的聊天文本，单次最多 8 MB。".into());
    }
    let base = dir.join("conversations");
    let folder = base.join("chatgpt");
    if base.is_symlink() || folder.is_symlink() { return Err("请检查对话目录。".into()); }
    fs::create_dir_all(&folder).map_err(|e| e.to_string())?;
    let rel = dialogue_path(data);
    let file = dir.join(&rel);
    if file.is_symlink() { return Err("会话目标不可写。".into()); }
    if !file.exists() { crate::memory_store::atomic_write(&file, content)?; }
    if fs::read(&file).map_err(|e| e.to_string())? != data { return Err("同名文件内容不同，已停止写入。".into()); }
    Ok(rel)
}

fn collect_dialogues(root: &Path, dir: &Path, depth: u8, out: &mut Vec<SessionItem>) {
    if dir.is_symlink() || depth > 6 { return; }
    let Ok(files) = fs::read_dir(dir) else { return; };
    for f in files.flatten() {
        let p = f.path();
        if p.is_symlink() { continue; }
        if p.is_dir() { collect_dialogues(root, &p, depth+1, out); continue; }
        if !p.is_file() || p.extension().and_then(|v| v.to_str()) != Some("md") { continue; }
        let bytes = p.metadata().map(|m| m.len()).unwrap_or(0);
        let ms = mod_ms_of(&p);
        let rel = p.strip_prefix(root).unwrap().to_string_lossy();
        let title = fs::File::open(&p).ok().and_then(|file| {
            let mut buf = Vec::new();
            file.take(1024).read_to_end(&mut buf).ok()?;
            Some(String::from_utf8_lossy(&buf).lines().find(|l| !l.trim().is_empty())?
                .trim_start_matches('#').trim().chars().take(90).collect())
        }).unwrap_or_else(|| rel.to_string());
        out.push(SessionItem { id:rel.to_string(), host:"markdown".into(), scope:"cloud".into(),
            project_name:"对话文档".into(),project_path:"conversations".into(),title,preview:String::new(),
            updated_at_ms:ms,updated_label:format_ts_label(ms),size_bytes:bytes,size_human:format_bytes(bytes),
            compressed_bytes:0,compressed_human:String::new(),is_orchestrator:true,file_path:p.to_string_lossy().into_owned() });
    }
}

fn save_cloud_index(capsule_dir: &Path, idx: &CloudSessionsIndex) -> Result<(), String> {
    let dir = cloud_sessions_dir(capsule_dir);
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let body = serde_json::to_string_pretty(idx).map_err(|e| e.to_string())? + "\n";
    crate::memory_store::atomic_write(&dir.join("index.json"), &body)
}

pub fn list_cloud_sessions(capsule_dir: &Path) -> Result<Vec<SessionItem>, String> {
    let mut idx = load_cloud_index(capsule_dir)?;
    for s in &mut idx.sessions {
        s.file_path = archive_path(capsule_dir, &s.host, &s.id)?.to_string_lossy().into_owned();
        s.project_path = String::new();
        s.scope = "cloud".to_string();
        s.updated_label = format_ts_label(s.updated_at_ms);
    }
    collect_dialogues(capsule_dir, &capsule_dir.join("conversations"), 0, &mut idx.sessions);
    idx.sessions.sort_by(|a, b| b.updated_at_ms.cmp(&a.updated_at_ms));
    Ok(idx.sessions)
}

pub fn sync_sessions_to_cloud(
    capsule_dir: &Path,
    targets: &[(String, String, String, String)], // (id, host, file_path, project_name)
    smart_slim: bool,
    delete_local: bool,
) -> Result<SyncSessionsResult, String> {
    // Older clients may still request deletion. Reject before writing anything.
    if delete_local {
        return Err("归档只会写入本机工作副本，不能自动删除原件。请改用保留本地的归档操作。".into());
    }
    if targets.is_empty() {
        return Err("请至少勾选一条本地会话".to_string());
    }
    let mut idx = load_cloud_index(capsule_dir)?;
    let mut synced = 0usize;
    let mut total_orig = 0u64;
    let mut total_comp = 0u64;

    for (id, host, file_path, project_name) in targets {
        let src = Path::new(file_path);
        if !src.is_file() {
            return Err(format!("会话源文件不可用：{}", src.display()));
        }
        let raw_bytes = fs::read(src).map_err(|e| format!("读取会话失败: {}", e))?;
        let orig_len = raw_bytes.len() as u64;
        total_orig += orig_len;

        let is_binary_db = file_path.ends_with(".db") || file_path.ends_with(".sqlite");
        let to_compress = if smart_slim && !is_binary_db {
            let txt = String::from_utf8_lossy(&raw_bytes);
            smart_slim_jsonl(&txt).into_bytes()
        } else {
            raw_bytes
        };

        let gz = gzip_bytes(&to_compress)?;
        let comp_len = gz.len() as u64;
        total_comp += comp_len;

        let dst = archive_path(capsule_dir, host, id)?;
        let host_dir = cloud_sessions_dir(capsule_dir).join(host);
        fs::create_dir_all(&host_dir).map_err(|e| e.to_string())?;
        let tmp = dst.with_extension("writing");
        fs::write(&tmp, &gz).and_then(|_| fs::rename(&tmp, &dst))
            .map_err(|e| format!("写入本地会话归档失败: {}", e))?;

        let (title, preview, is_orch) = extract_head_snippet(src);
        let ms = mod_ms_of(src);
        let item = SessionItem {
            id: id.clone(),
            host: host.clone(),
            scope: "cloud".to_string(),
            project_name: project_name.clone(),
            project_path: String::new(),
            title,
            preview,
            updated_at_ms: ms,
            updated_label: format_ts_label(ms),
            size_bytes: orig_len,
            size_human: format_bytes(orig_len),
            compressed_bytes: comp_len,
            compressed_human: format_bytes(comp_len),
            is_orchestrator: is_orch,
            file_path: String::new(),
        };

        if let Some(pos) = idx.sessions.iter().position(|x| x.id == *id && x.host == *host) {
            idx.sessions[pos] = item;
        } else {
            idx.sessions.push(item);
        }
        synced += 1;

    }

    save_cloud_index(capsule_dir, &idx)?;
    let saved_pct = if total_orig > 0 && total_orig > total_comp {
        (((total_orig - total_comp) * 100) / total_orig).min(99) as u8
    } else {
        0
    };
    let msg = format!(
        "已归档 {} 条会话到本机工作副本（{} → {}，节省 {}%）。原件已保留，尚未推送到 GitHub。",
        synced,
        format_bytes(total_orig),
        format_bytes(total_comp),
        saved_pct,
    );
    Ok(SyncSessionsResult {
        synced_count: synced,
        deleted_local_count: 0,
        orig_bytes: total_orig,
        compressed_bytes: total_comp,
        saved_percent: saved_pct,
        message: msg,
    })
}

pub fn restore_cloud_session_to_local(capsule_dir: &Path, host: &str, id: &str) -> Result<String, String> {
    let gz_path = archive_path(capsule_dir, host, id)?;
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
    if dst.exists() {
        if fs::read(&dst).map_err(|e| e.to_string())? == raw { return Ok("相同的会话已在本机。".into()); }
        return Err("本机已有不同版本的会话，未覆盖原件。".into());
    }
    fs::OpenOptions::new().write(true).create_new(true).open(&dst)
        .and_then(|mut f| f.write_all(&raw)).map_err(|e| format!("写入本地会话失败: {}", e))?;
    Ok(format!("已无损解压并还原到 {} 本地目录：{}", host, dst.display()))
}

pub fn preview_session(scope: &str, file_path: &str) -> Result<String, String> {
    if file_path.trim().is_empty() {
        return Ok("该会话记录仅存在于宿主索引库中，暂无本地独立文本日志文件。".to_string());
    }
    let p = Path::new(file_path);
    if !p.is_file() {
        return Ok("未找到该会话的本地日志文件（可能已清理或仅保留摘要索引）。".to_string());
    }
    if file_path.ends_with(".db") || file_path.ends_with(".sqlite") {
        let sz = p.metadata().map(|m| format_bytes(m.len())).unwrap_or_default();
        return Ok(format!(
            "该会话存储为 Antigravity 原生二进制 SQLite 数据库（{}，大小 {}）。\n\n支持直接勾选并 Gzip 无损压缩归档至云端仓库，暂不支持纯文本展开预览。",
            p.file_name().and_then(|n| n.to_str()).unwrap_or("conversation.db"),
            sz
        ));
    }
    let raw = if (scope == "cloud" && !file_path.ends_with(".md")) || file_path.ends_with(".gz") {
        let gz = fs::read(p).map_err(|e| format!("读取压缩文件失败: {}", e))?;
        String::from_utf8_lossy(&gunzip_bytes(&gz)?).to_string()
    } else {
        let bytes = fs::read(p).map_err(|e| format!("读取文件失败: {}", e))?;
        String::from_utf8_lossy(&bytes).to_string()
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
    let gz_path = archive_path(capsule_dir, host, id)?;
    let mut idx = load_cloud_index(capsule_dir)?;
    if gz_path.is_file() { fs::remove_file(&gz_path).map_err(|e| e.to_string())?; }
    idx.sessions.retain(|x| !(x.id == id && x.host == host));
    save_cloud_index(capsule_dir, &idx)?;
    Ok("本地副本已删除，尚未同步到 GitHub".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn archive_preserves_source_even_on_failure() {
        let root = std::env::temp_dir().join(format!("orch-archive-{}", std::process::id()));
        fs::create_dir(&root).unwrap();
        let src = root.join("source.jsonl");
        let raw = b"{\"text\":\"hello\"}\n";
        fs::write(&src, raw).unwrap();
        let targets = [("one".into(), "codex".into(), src.to_string_lossy().into_owned(), "demo".into())];
        assert!(sync_sessions_to_cloud(&root, &targets, false, true).is_err());
        assert!(!root.join("sessions").exists());
        let index = root.join("sessions/index.json");
        fs::create_dir_all(&index).unwrap();
        assert!(sync_sessions_to_cloud(&root, &targets, false, false).is_err());
        assert_eq!(fs::read(&src).unwrap(), raw);
        fs::remove_dir(&index).unwrap();
        let result = sync_sessions_to_cloud(&root, &targets, false, false).unwrap();
        assert_eq!(result.deleted_local_count, 0);
        assert_eq!(fs::read(&src).unwrap(), raw);
        let gz = fs::read(root.join("sessions/codex/one.jsonl.gz")).unwrap();
        assert_eq!(gunzip_bytes(&gz).unwrap(), raw);
        assert_eq!(list_cloud_sessions(&root).unwrap().len(), 1);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn merge_independent_session_indexes_without_absorbing_conflicting_versions() {
        let index = |id: &str, text: &str| serde_json::json!({"sessions":[{
            "host":"codex","id":id,"title":text,"file_path":"/another/computer"
        }]}).to_string();
        let x = index("a","first");
        let y = index("b","second");
        let merged = merge_index("",&x,&y).unwrap();
        assert!(!merged.contains("another/computer"));
        assert_eq!(serde_json::from_str::<Value>(&merged).unwrap()["sessions"].as_array().unwrap().len(),2);
        assert!(merge_index("",&x,&index("a","different")).is_err());
        assert!(merge_index("",&x,"broken").is_err());
    }

    #[test]
    fn markdown_import_is_idempotent_and_portable() {
        let root = std::env::temp_dir().join(crate::jobs::gen_id("chat-archive"));
        let message = "# Greeting\\nHello";
        let path = import_dialogue(&root,message).unwrap();
        assert_eq!(path,import_dialogue(&root,message).unwrap());
        let list = list_cloud_sessions(&root).unwrap();
        assert_eq!(list.len(),1);
        assert_eq!(preview_session("cloud",&list[0].file_path).unwrap(),message);
        assert!(archive_path(&root,"codex","../data").is_err());
        fs::remove_dir_all(root).unwrap();
    }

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
