use chrono::Local;
use fs2::FileExt;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryEvent {
    pub id: String,
    pub ver: u64,
    pub ts: String,
    /// "add" | "supersede" | "delete"
    pub op: String,
    pub category: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub target_id: Option<String>,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub source_host: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ActiveHabit {
    pub id: String,
    pub category: String,
    pub text: String,
    pub date: String,
    pub source_host: String,
    pub ver: u64,
}

fn lock_file_path(orch_home: &Path) -> PathBuf {
    orch_home.join("memory").join(".mem.lock")
}

fn events_path(orch_home: &Path) -> PathBuf {
    orch_home.join("memory").join("events.jsonl")
}

fn habits_path(orch_home: &Path) -> PathBuf {
    orch_home.join("memory").join("habits.md")
}

fn changelog_path(orch_home: &Path) -> PathBuf {
    orch_home.join("evolution").join("changelog.md")
}

fn acquire_lock(orch_home: &Path) -> Result<File, String> {
    let mem_dir = orch_home.join("memory");
    fs::create_dir_all(&mem_dir).map_err(|e| format!("create memory dir failed: {}", e))?;
    let f = OpenOptions::new()
        .create(true)
        .read(true)
        .write(true)
        .open(lock_file_path(orch_home))
        .map_err(|e| format!("open lock file failed: {}", e))?;
    f.lock_exclusive()
        .map_err(|e| format!("acquire file lock failed: {}", e))?;
    Ok(f)
}

fn atomic_write(path: &Path, content: &str) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    }
    let tmp = path.with_extension("tmp");
    fs::write(&tmp, content).map_err(|e| e.to_string())?;
    fs::rename(&tmp, path).map_err(|e| e.to_string())
}

fn make_event_id(ver: u64) -> String {
    let nanos = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0) & 0xffff;
    format!("h{:04}-{:04x}", ver, nanos)
}

fn normalize_habit_text(s: &str) -> String {
    let t = s.trim();
    if let Some(rest) = t.strip_prefix("- ") {
        let rest = rest.trim();
        if rest.starts_with('[') && rest.len() > 12 && rest.as_bytes()[11] == b']' {
            return rest[12..].trim().to_string();
        }
        return rest.to_string();
    }
    t.to_string()
}

/// Bootstrap events.jsonl from existing habits.md if events.jsonl does not exist yet.
fn ensure_events_bootstrapped_locked(orch_home: &Path) -> Result<Vec<MemoryEvent>, String> {
    let ep = events_path(orch_home);
    if ep.is_file() {
        return read_events_raw(&ep);
    }

    let mut events = Vec::new();
    let hp = habits_path(orch_home);
    if hp.is_file() {
        if let Ok(raw) = fs::read_to_string(&hp) {
            let mut cur_cat = "编排与调度".to_string();
            let mut ver = 0u64;
            for line in raw.lines() {
                let t = line.trim();
                if let Some(cat) = t.strip_prefix("## ") {
                    cur_cat = cat.trim().to_string();
                } else if t.starts_with("- ") {
                    let clean = normalize_habit_text(t);
                    if !clean.is_empty() {
                        ver += 1;
                        let date = if t.len() > 14 && t.as_bytes()[2] == b'[' && t.as_bytes()[13] == b']' {
                            t[3..13].to_string()
                        } else {
                            Local::now().format("%Y-%m-%d").to_string()
                        };
                        events.push(MemoryEvent {
                            id: format!("h{:04}-seed", ver),
                            ver,
                            ts: format!("{}T00:00:00+08:00", date),
                            op: "add".to_string(),
                            category: cur_cat.clone(),
                            text: clean,
                            target_id: None,
                            reason: "bootstrap import from habits.md".to_string(),
                            source_host: "seed".to_string(),
                        });
                    }
                }
            }
        }
    }

    if !events.is_empty() {
        write_events_atomic(&ep, &events)?;
    }
    Ok(events)
}

pub fn read_events_raw(path: &Path) -> Result<Vec<MemoryEvent>, String> {
    if !path.is_file() {
        return Ok(Vec::new());
    }
    let text = fs::read_to_string(path).map_err(|e| e.to_string())?;
    let mut out = Vec::new();
    for line in text.lines() {
        let s = line.trim();
        if s.is_empty() {
            continue;
        }
        if let Ok(ev) = serde_json::from_str::<MemoryEvent>(s) {
            out.push(ev);
        }
    }
    Ok(out)
}

fn write_events_atomic(path: &Path, events: &[MemoryEvent]) -> Result<(), String> {
    let mut buf = String::new();
    for ev in events {
        let line = serde_json::to_string(ev).map_err(|e| e.to_string())?;
        buf.push_str(&line);
        buf.push('\n');
    }
    atomic_write(path, &buf)
}

pub fn materialize_active_habits(events: &[MemoryEvent]) -> Vec<ActiveHabit> {
    let mut active: Vec<ActiveHabit> = Vec::new();
    for ev in events {
        let date = if ev.ts.len() >= 10 {
            ev.ts[..10].to_string()
        } else {
            Local::now().format("%Y-%m-%d").to_string()
        };
        match ev.op.as_str() {
            "add" => {
                if !active.iter().any(|h| h.text == ev.text) {
                    active.push(ActiveHabit {
                        id: ev.id.clone(),
                        category: ev.category.clone(),
                        text: ev.text.clone(),
                        date,
                        source_host: ev.source_host.clone(),
                        ver: ev.ver,
                    });
                }
            }
            "supersede" => {
                if let Some(ref tid) = ev.target_id {
                    active.retain(|h| h.id != *tid && h.text != *tid);
                }
                if !ev.text.trim().is_empty() {
                    active.push(ActiveHabit {
                        id: ev.id.clone(),
                        category: ev.category.clone(),
                        text: ev.text.clone(),
                        date,
                        source_host: ev.source_host.clone(),
                        ver: ev.ver,
                    });
                }
            }
            "delete" => {
                if let Some(ref tid) = ev.target_id {
                    active.retain(|h| h.id != *tid && h.text != *tid);
                } else if !ev.text.is_empty() {
                    active.retain(|h| h.text != ev.text && h.id != ev.text);
                }
            }
            _ => {}
        }
    }
    active
}

fn render_habits_md(orch_home: &Path, events: &[MemoryEvent]) -> Result<(), String> {
    let active = materialize_active_habits(events);
    let default_cats = ["编排与调度", "编码与工程", "表达与交付", "避坑与禁忌"];
    let mut grouped: BTreeMap<String, Vec<&ActiveHabit>> = BTreeMap::new();
    for h in &active {
        grouped.entry(h.category.clone()).or_default().push(h);
    }

    let mut out = String::from(
        "# User Habits（L2 领域习惯库）\n\n\
        > 由 `memory/events.jsonl` 自动物化生成，跨多主控并发安全。超过 80 条时建议整理。\n",
    );

    let mut emitted = HashSet::new();
    for cat in default_cats {
        out.push_str(&format!("\n## {}\n", cat));
        emitted.insert(cat.to_string());
        if let Some(items) = grouped.get(cat) {
            for h in items {
                let tag = if !h.source_host.is_empty() && h.source_host != "seed" {
                    format!(" `[via:{}]`", h.source_host)
                } else {
                    String::new()
                };
                out.push_str(&format!("- [{}] {}{}\n", h.date, h.text, tag));
            }
        }
    }
    for (cat, items) in &grouped {
        if emitted.contains(cat) {
            continue;
        }
        out.push_str(&format!("\n## {}\n", cat));
        for h in items {
            let tag = if !h.source_host.is_empty() && h.source_host != "seed" {
                format!(" `[via:{}]`", h.source_host)
            } else {
                String::new()
            };
            out.push_str(&format!("- [{}] {}{}\n", h.date, h.text, tag));
        }
    }
    atomic_write(&habits_path(orch_home), &out)
}

fn append_changelog_line(orch_home: &Path, kind: &str, summary: &str, trigger: &str) {
    let today = Local::now().format("%Y-%m-%d").to_string();
    let line = format!(
        "| {} | {} | {} | {} |\n",
        today,
        kind,
        summary.replace('|', "/"),
        trigger.replace('|', "/")
    );
    if let Ok(mut f) = OpenOptions::new()
        .create(true)
        .append(true)
        .open(changelog_path(orch_home))
    {
        let _ = f.write_all(line.as_bytes());
    }
}

pub fn current_version(orch_home: &Path) -> u64 {
    let ep = events_path(orch_home);
    read_events_raw(&ep)
        .ok()
        .and_then(|evs| evs.iter().map(|e| e.ver).max())
        .unwrap_or(0)
}

pub fn events_since(orch_home: &Path, since_ver: u64) -> (u64, Vec<MemoryEvent>) {
    let ep = events_path(orch_home);
    let evs = read_events_raw(&ep).unwrap_or_default();
    let max_ver = evs.iter().map(|e| e.ver).max().unwrap_or(0);
    let delta: Vec<MemoryEvent> = evs.into_iter().filter(|e| e.ver > since_ver).collect();
    (max_ver, delta)
}

pub fn list_active_habits(orch_home: &Path) -> Result<Vec<ActiveHabit>, String> {
    let _lock = acquire_lock(orch_home)?;
    let events = ensure_events_bootstrapped_locked(orch_home)?;
    Ok(materialize_active_habits(&events))
}

pub fn add_habit(
    orch_home: &Path,
    category: &str,
    text: &str,
    reason: &str,
    source_host: &str,
) -> Result<(MemoryEvent, bool), String> {
    let text = text.trim();
    if text.is_empty() {
        return Err("习惯内容不能为空".to_string());
    }
    let category = if category.trim().is_empty() {
        "编排与调度"
    } else {
        category.trim()
    };

    let _lock = acquire_lock(orch_home)?;
    let mut events = ensure_events_bootstrapped_locked(orch_home)?;
    let active = materialize_active_habits(&events);
    if let Some(existing) = active.iter().find(|h| h.text == text) {
        return Ok((
            MemoryEvent {
                id: existing.id.clone(),
                ver: existing.ver,
                ts: Local::now().to_rfc3339(),
                op: "add".to_string(),
                category: existing.category.clone(),
                text: existing.text.clone(),
                target_id: None,
                reason: "already exists".to_string(),
                source_host: existing.source_host.clone(),
            },
            false,
        ));
    }

    let next_ver = events.iter().map(|e| e.ver).max().unwrap_or(0) + 1;
    let ev = MemoryEvent {
        id: make_event_id(next_ver),
        ver: next_ver,
        ts: Local::now().to_rfc3339(),
        op: "add".to_string(),
        category: category.to_string(),
        text: text.to_string(),
        target_id: None,
        reason: if reason.trim().is_empty() {
            "日常互动沉淀".to_string()
        } else {
            reason.trim().to_string()
        },
        source_host: source_host.to_string(),
    };
    events.push(ev.clone());
    write_events_atomic(&events_path(orch_home), &events)?;
    render_habits_md(orch_home, &events)?;
    append_changelog_line(orch_home, "habit", &format!("[{}] {}", category, text), &ev.reason);
    Ok((ev, true))
}

pub fn supersede_habit(
    orch_home: &Path,
    target_id_or_text: &str,
    new_text: &str,
    category: Option<&str>,
    reason: &str,
    source_host: &str,
) -> Result<MemoryEvent, String> {
    let target = target_id_or_text.trim();
    let new_text = new_text.trim();
    if target.is_empty() || new_text.is_empty() {
        return Err("target 与 new_text 均不能为空".to_string());
    }
    let _lock = acquire_lock(orch_home)?;
    let mut events = ensure_events_bootstrapped_locked(orch_home)?;
    let active = materialize_active_habits(&events);
    let matched = active
        .iter()
        .find(|h| h.id == target || h.text.contains(target));
    let resolved_id = matched.map(|h| h.id.clone()).unwrap_or_else(|| target.to_string());
    let resolved_cat = category
        .filter(|c| !c.trim().is_empty())
        .map(|c| c.trim().to_string())
        .or_else(|| matched.map(|h| h.category.clone()))
        .unwrap_or_else(|| "编排与调度".to_string());

    let next_ver = events.iter().map(|e| e.ver).max().unwrap_or(0) + 1;
    let ev = MemoryEvent {
        id: make_event_id(next_ver),
        ver: next_ver,
        ts: Local::now().to_rfc3339(),
        op: "supersede".to_string(),
        category: resolved_cat.clone(),
        text: new_text.to_string(),
        target_id: Some(resolved_id.clone()),
        reason: if reason.trim().is_empty() {
            "更新替代旧习惯".to_string()
        } else {
            reason.trim().to_string()
        },
        source_host: source_host.to_string(),
    };
    events.push(ev.clone());
    write_events_atomic(&events_path(orch_home), &events)?;
    render_habits_md(orch_home, &events)?;
    append_changelog_line(
        orch_home,
        "supersede",
        &format!("[{}] {} -> {}", resolved_cat, resolved_id, new_text),
        &ev.reason,
    );
    Ok(ev)
}

pub fn delete_habit(
    orch_home: &Path,
    target_id_or_text: &str,
    reason: &str,
    source_host: &str,
) -> Result<MemoryEvent, String> {
    let target = target_id_or_text.trim();
    if target.is_empty() {
        return Err("目标习惯 ID 或文本不能为空".to_string());
    }
    let _lock = acquire_lock(orch_home)?;
    let mut events = ensure_events_bootstrapped_locked(orch_home)?;
    let active = materialize_active_habits(&events);
    let matched = active
        .iter()
        .find(|h| h.id == target || h.text == target || h.text.contains(target))
        .ok_or_else(|| format!("未找到匹配的习惯：{}", target))?;

    let next_ver = events.iter().map(|e| e.ver).max().unwrap_or(0) + 1;
    let ev = MemoryEvent {
        id: make_event_id(next_ver),
        ver: next_ver,
        ts: Local::now().to_rfc3339(),
        op: "delete".to_string(),
        category: matched.category.clone(),
        text: matched.text.clone(),
        target_id: Some(matched.id.clone()),
        reason: if reason.trim().is_empty() {
            "用户手动撤销/删除".to_string()
        } else {
            reason.trim().to_string()
        },
        source_host: source_host.to_string(),
    };
    events.push(ev.clone());
    write_events_atomic(&events_path(orch_home), &events)?;
    render_habits_md(orch_home, &events)?;
    append_changelog_line(orch_home, "delete", &format!("删除习惯 {}", matched.text), &ev.reason);
    Ok(ev)
}

/// Conflict-free semantic merge of `local_events` into `orch_home`'s current `events.jsonl`
/// (typically called right after `git reset --hard origin/HEAD`).
pub fn semantic_merge_events(orch_home: &Path, local_events: &[MemoryEvent]) -> Result<usize, String> {
    let _lock = acquire_lock(orch_home)?;
    let mut merged = ensure_events_bootstrapped_locked(orch_home)?;
    let mut seen_ids: HashSet<String> = merged.iter().map(|e| e.id.clone()).collect();
    let mut max_ver = merged.iter().map(|e| e.ver).max().unwrap_or(0);
    let mut added = 0usize;

    for ev in local_events {
        if seen_ids.contains(&ev.id) {
            continue;
        }
        // Avoid duplicating identical seed imports
        if ev.source_host == "seed" && merged.iter().any(|m| m.op == "add" && m.text == ev.text) {
            continue;
        }
        let mut cloned = ev.clone();
        max_ver += 1;
        cloned.ver = max_ver;
        seen_ids.insert(cloned.id.clone());
        merged.push(cloned);
        added += 1;
    }

    if added > 0 {
        write_events_atomic(&events_path(orch_home), &merged)?;
        render_habits_md(orch_home, &merged)?;
    }
    Ok(added)
}

/// Conflict-free semantic merge of decisions.jsonl
pub fn semantic_merge_decisions(orch_home: &Path, local_lines: &[String]) -> Result<usize, String> {
    let p = orch_home.join("memory").join("decisions.jsonl");
    let mut existing: Vec<String> = if p.is_file() {
        fs::read_to_string(&p)
            .unwrap_or_default()
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect()
    } else {
        Vec::new()
    };
    let mut seen: HashSet<String> = existing.iter().cloned().collect();
    let mut added = 0usize;
    for l in local_lines {
        let s = l.trim().to_string();
        if !s.is_empty() && !seen.contains(&s) {
            seen.insert(s.clone());
            existing.push(s);
            added += 1;
        }
    }
    if added > 0 {
        atomic_write(&p, &(existing.join("\n") + "\n"))?;
    }
    Ok(added)
}

// ==================== v5.2 ADVANCED MEMORY & EVOLUTION ENGINE ====================

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ProcedureItem {
    pub id: String,
    pub title: String,
    pub trigger: String,
    #[serde(default)]
    pub steps: Vec<String>,
    #[serde(default)]
    pub verify: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default = "default_active_status")]
    pub status: String, // "active" | "archived"
    #[serde(default)]
    pub hits: u32,
    #[serde(default)]
    pub last_hit_at: String,
    #[serde(default)]
    pub created_at: String,
    #[serde(default)]
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DecisionItem {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub decision: String,
    #[serde(default)]
    pub reason: String,
    #[serde(default)]
    pub rejected: Vec<String>,
    #[serde(default = "default_active_status")]
    pub status: String, // "active" | "superseded" | "archived"
    #[serde(default)]
    pub hits: u32,
    #[serde(default)]
    pub source_host: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EvolutionProposal {
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub created_at: String,
    /// "core" (general -> Core Identity) | "workspace" (domain -> Project Workspace)
    #[serde(default = "default_ws_scope")]
    pub scope: String,
    /// "habit" | "procedure" | "decision" | "pitfall"
    #[serde(default = "default_proc_kind")]
    pub kind: String,
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub content: String,
    #[serde(default)]
    pub trigger: String,
    #[serde(default)]
    pub steps: Vec<String>,
    #[serde(default)]
    pub verify: String,
    #[serde(default)]
    pub rejected: Vec<String>,
    #[serde(default)]
    pub evidence: String,
    #[serde(default = "default_pending_status")]
    pub status: String, // "pending" | "accepted" | "rejected"
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RecalledMemory {
    pub capsule: String,
    pub kind: String, // "procedure" | "decision" | "pitfall" | "habit"
    pub id: String,
    pub title: String,
    pub body: String,
    pub score: f32,
}

fn default_active_status() -> String {
    "active".to_string()
}
fn default_ws_scope() -> String {
    "workspace".to_string()
}
fn default_proc_kind() -> String {
    "procedure".to_string()
}
fn default_pending_status() -> String {
    "pending".to_string()
}

fn make_short_id(prefix: &str) -> String {
    let nanos = chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0) & 0xffffffff;
    format!("{}-{:08x}", prefix, nanos)
}

fn read_jsonl<T: serde::de::DeserializeOwned>(p: &Path) -> Vec<T> {
    let Ok(raw) = fs::read_to_string(p) else {
        return Vec::new();
    };
    raw.lines()
        .filter_map(|l| {
            let t = l.trim();
            if t.is_empty() {
                None
            } else {
                serde_json::from_str::<T>(t).ok()
            }
        })
        .collect()
}

fn write_jsonl<T: Serialize>(p: &Path, items: &[T]) -> Result<(), String> {
    let mut buf = String::new();
    for it in items {
        buf.push_str(&serde_json::to_string(it).map_err(|e| e.to_string())?);
        buf.push('\n');
    }
    atomic_write(p, &buf)
}

// ---- Procedures ----
pub fn list_procedures(dir: &Path) -> Vec<ProcedureItem> {
    read_jsonl(&dir.join("memory/procedures.jsonl"))
}

pub fn upsert_procedure(dir: &Path, mut item: ProcedureItem) -> Result<ProcedureItem, String> {
    let _lock = acquire_lock(dir)?;
    let p = dir.join("memory/procedures.jsonl");
    let mut list: Vec<ProcedureItem> = read_jsonl(&p);
    if item.id.trim().is_empty() {
        item.id = make_short_id("proc");
    }
    if item.created_at.trim().is_empty() {
        item.created_at = Local::now().format("%Y-%m-%d").to_string();
    }
    if item.status.trim().is_empty() {
        item.status = "active".to_string();
    }
    if let Some(pos) = list.iter().position(|x| x.id == item.id) {
        list[pos] = item.clone();
    } else {
        list.push(item.clone());
    }
    write_jsonl(&p, &list)?;
    Ok(item)
}

pub fn archive_procedure(dir: &Path, id: &str, archived: bool) -> Result<(), String> {
    let _lock = acquire_lock(dir)?;
    let p = dir.join("memory/procedures.jsonl");
    let mut list: Vec<ProcedureItem> = read_jsonl(&p);
    for it in &mut list {
        if it.id == id {
            it.status = if archived { "archived" } else { "active" }.to_string();
        }
    }
    write_jsonl(&p, &list)
}

pub fn delete_procedure(dir: &Path, id: &str) -> Result<(), String> {
    let _lock = acquire_lock(dir)?;
    let p = dir.join("memory/procedures.jsonl");
    let mut list: Vec<ProcedureItem> = read_jsonl(&p);
    list.retain(|x| x.id != id);
    write_jsonl(&p, &list)
}

// ---- Decisions & Rejected Alternatives ----
pub fn list_decisions(dir: &Path) -> Vec<DecisionItem> {
    let p = dir.join("memory/decisions.jsonl");
    let Ok(raw) = fs::read_to_string(&p) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for (i, line) in raw.lines().enumerate() {
        let t = line.trim();
        if t.is_empty() {
            continue;
        }
        if let Ok(mut d) = serde_json::from_str::<DecisionItem>(t) {
            if d.id.is_empty() {
                d.id = format!("dec-legacy-{}", i + 1);
            }
            if d.status.is_empty() {
                d.status = "active".to_string();
            }
            out.push(d);
        }
    }
    out
}

pub fn log_decision_rich(
    dir: &Path,
    decision: &str,
    reason: &str,
    rejected: Vec<String>,
    source_host: &str,
) -> Result<DecisionItem, String> {
    let _lock = acquire_lock(dir)?;
    let p = dir.join("memory/decisions.jsonl");
    let mut list = list_decisions(dir);
    let item = DecisionItem {
        id: make_short_id("dec"),
        date: Local::now().format("%Y-%m-%d").to_string(),
        decision: decision.trim().to_string(),
        reason: reason.trim().to_string(),
        rejected: rejected.into_iter().map(|s| s.trim().to_string()).filter(|s| !s.is_empty()).collect(),
        status: "active".to_string(),
        hits: 0,
        source_host: source_host.to_string(),
    };
    list.push(item.clone());
    write_jsonl(&p, &list)?;
    Ok(item)
}

pub fn archive_decision(dir: &Path, id: &str, archived: bool) -> Result<(), String> {
    let _lock = acquire_lock(dir)?;
    let p = dir.join("memory/decisions.jsonl");
    let mut list = list_decisions(dir);
    for it in &mut list {
        if it.id == id {
            it.status = if archived { "archived" } else { "active" }.to_string();
        }
    }
    write_jsonl(&p, &list)
}

pub fn delete_decision(dir: &Path, id: &str) -> Result<(), String> {
    let _lock = acquire_lock(dir)?;
    let p = dir.join("memory/decisions.jsonl");
    let mut list = list_decisions(dir);
    list.retain(|x| x.id != id);
    write_jsonl(&p, &list)
}

// ---- Pitfalls ----
pub fn read_pitfalls(dir: &Path) -> String {
    fs::read_to_string(dir.join("memory/pitfalls.md")).unwrap_or_default()
}

pub fn save_pitfalls(dir: &Path, content: &str) -> Result<(), String> {
    atomic_write(&dir.join("memory/pitfalls.md"), content)
}

// ---- Evolution Queue & Log (Harness2) ----
pub fn list_evolution_proposals(dir: &Path) -> Vec<EvolutionProposal> {
    read_jsonl(&dir.join("memory/evolution_queue.jsonl"))
}

pub fn add_evolution_proposal(dir: &Path, mut prop: EvolutionProposal) -> Result<EvolutionProposal, String> {
    let _lock = acquire_lock(dir)?;
    let p = dir.join("memory/evolution_queue.jsonl");
    let mut list: Vec<EvolutionProposal> = read_jsonl(&p);
    if prop.id.trim().is_empty() {
        prop.id = make_short_id("evo");
    }
    if prop.created_at.trim().is_empty() {
        prop.created_at = Local::now().format("%Y-%m-%d %H:%M").to_string();
    }
    if prop.status.trim().is_empty() {
        prop.status = "pending".to_string();
    }
    list.push(prop.clone());
    write_jsonl(&p, &list)?;
    Ok(prop)
}

pub fn accept_evolution_proposal(
    queue_dir: &Path,
    core_dir: &Path,
    workspace_dir: &Path,
    id: &str,
) -> Result<String, String> {
    let mut list: Vec<EvolutionProposal> = read_jsonl(&queue_dir.join("memory/evolution_queue.jsonl"));
    let Some(pos) = list.iter().position(|x| x.id == id) else {
        return Err(format!("未找到进化建议 {}", id));
    };
    let prop = list[pos].clone();
    let target_dir = if prop.scope == "core" { core_dir } else { workspace_dir };
    match prop.kind.as_str() {
        "habit" => {
            let text = if !prop.content.trim().is_empty() {
                prop.content.trim()
            } else {
                prop.title.trim()
            };
            let _ = add_habit(target_dir, "编排与调度", text, &prop.evidence, "evolution")?;
        }
        "procedure" => {
            upsert_procedure(
                target_dir,
                ProcedureItem {
                    id: String::new(),
                    title: prop.title.clone(),
                    trigger: if prop.trigger.is_empty() { prop.title.clone() } else { prop.trigger.clone() },
                    steps: if prop.steps.is_empty() && !prop.content.is_empty() {
                        vec![prop.content.clone()]
                    } else {
                        prop.steps.clone()
                    },
                    verify: prop.verify.clone(),
                    tags: vec!["evolution".to_string()],
                    status: "active".to_string(),
                    hits: 0,
                    last_hit_at: String::new(),
                    created_at: String::new(),
                    source: prop.evidence.clone(),
                },
            )?;
        }
        "decision" => {
            log_decision_rich(
                target_dir,
                if prop.title.is_empty() { &prop.content } else { &prop.title },
                &prop.content,
                prop.rejected.clone(),
                "evolution",
            )?;
        }
        "pitfall" => {
            let cur = read_pitfalls(target_dir);
            let date = Local::now().format("%Y-%m-%d").to_string();
            let entry = format!("\n- [{}] **{}**：{}\n", date, prop.title.trim(), prop.content.trim());
            save_pitfalls(target_dir, &(cur.trim_end().to_string() + &entry))?;
        }
        _ => {
            let _ = add_habit(target_dir, "编排与调度", &prop.content, &prop.evidence, "evolution")?;
        }
    }

    list[pos].status = "accepted".to_string();
    write_jsonl(&queue_dir.join("memory/evolution_queue.jsonl"), &list)?;

    // Append verifiable evolution log
    let log_entry = serde_json::json!({
        "ts": Local::now().to_rfc3339(),
        "proposal_id": prop.id,
        "scope": prop.scope,
        "kind": prop.kind,
        "title": prop.title,
        "evidence": prop.evidence,
        "action": "accepted"
    });
    let log_path = target_dir.join("memory/evolution_log.jsonl");
    if let Some(parent) = log_path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&log_path) {
        let _ = writeln!(f, "{}", log_entry);
    }

    Ok(format!(
        "已采纳「{}」并写入{}（已记入 evolution_log.jsonl）",
        prop.title,
        if prop.scope == "core" { "核心身份库" } else { "当前项目库" }
    ))
}

pub fn reject_evolution_proposal(queue_dir: &Path, id: &str) -> Result<String, String> {
    let p = queue_dir.join("memory/evolution_queue.jsonl");
    let mut list: Vec<EvolutionProposal> = read_jsonl(&p);
    for it in &mut list {
        if it.id == id {
            it.status = "rejected".to_string();
        }
    }
    write_jsonl(&p, &list)?;
    Ok("已驳回该进化建议".to_string())
}

// ---- L0 / L1 / L2 Progressive Disclosure & Memory Tree (OpenViking) ----
fn extract_l0(raw: &str) -> String {
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() || t.starts_with('#') || t.starts_with("<!--") || t.starts_with("---") || t.starts_with('>') {
            continue;
        }
        let clean = t.trim_start_matches('-').trim_start_matches('*').trim().replace("**", "");
        if clean.chars().count() >= 4 {
            return clean.chars().take(84).collect();
        }
    }
    "（空文档）".to_string()
}

fn extract_l1(raw: &str) -> String {
    let mut out = Vec::new();
    let mut bullets_in_sec = 0usize;
    for line in raw.lines() {
        let t = line.trim();
        if t.starts_with('#') {
            out.push(t.to_string());
            bullets_in_sec = 0;
        } else if (t.starts_with("- ") || t.starts_with("* ")) && bullets_in_sec < 3 {
            out.push(t.chars().take(120).collect());
            bullets_in_sec += 1;
        }
        if out.len() >= 22 {
            break;
        }
    }
    if out.is_empty() {
        raw.chars().take(600).collect()
    } else {
        out.join("\n")
    }
}

pub fn read_memory_layered(dir: &Path, rel_path: &str, level: &str) -> Result<String, String> {
    if rel_path.contains("..") || rel_path.starts_with('/') || rel_path.starts_with('\\') {
        return Err("非法路径".to_string());
    }
    let p = dir.join(rel_path);
    let raw = fs::read_to_string(&p).map_err(|e| format!("读取 {} 失败: {}", rel_path, e))?;
    match level.to_uppercase().as_str() {
        "L0" => Ok(extract_l0(&raw)),
        "L1" => Ok(extract_l1(&raw)),
        _ => Ok(raw),
    }
}

pub fn build_memory_tree(dir: &Path, slug: &str, repo_name: &str) -> String {
    let candidates = [
        "PROFILE.md",
        "PROJECT.md",
        "ROADMAP.md",
        "STYLE_GUIDE.md",
        "TOPICS.md",
        "SOURCES.md",
        "SYNTHESIS.md",
        "memory/habits.md",
        "memory/pitfalls.md",
        "memory/procedures.jsonl",
        "memory/decisions.jsonl",
        "memory/evolution_log.jsonl",
    ];
    let mut lines = vec![format!("📁 {} ({})", repo_name, slug)];
    let mut index_entries = Vec::new();
    for rel in candidates {
        let p = dir.join(rel);
        if !p.is_file() {
            continue;
        }
        let l0 = if rel.ends_with(".jsonl") {
            let cnt = fs::read_to_string(&p)
                .map(|s| s.lines().filter(|l| !l.trim().is_empty()).count())
                .unwrap_or(0);
            format!("结构化记录 {} 条", cnt)
        } else {
            fs::read_to_string(&p)
                .map(|s| extract_l0(&s))
                .unwrap_or_default()
        };
        lines.push(format!("  ├─ {} — {}", rel, l0));
        index_entries.push(serde_json::json!({ "path": rel, "l0": l0 }));
    }
    // Persist lightweight .orch-index.json
    let idx_json = serde_json::json!({
        "updated_at": Local::now().to_rfc3339(),
        "slug": slug,
        "repo": repo_name,
        "files": index_entries
    });
    let _ = atomic_write(
        &dir.join(".orch-index.json"),
        &(serde_json::to_string_pretty(&idx_json).unwrap_or_default() + "\n"),
    );
    lines.join("\n")
}

// ---- Local 1ms Hybrid Recall (Keyword + Bigram + Hits + Rejected Boost) ----
fn tokenize_query(q: &str) -> Vec<String> {
    let lower = q.to_lowercase();
    let mut toks = Vec::new();
    for w in lower.split(|c: char| !c.is_alphanumeric() && !('\u{4e00}'..='\u{9fff}').contains(&c)) {
        if w.is_empty() {
            continue;
        }
        toks.push(w.to_string());
        let chars: Vec<char> = w.chars().collect();
        if chars.len() >= 2 && chars.iter().any(|c| ('\u{4e00}'..='\u{9fff}').contains(c)) {
            for win in chars.windows(2) {
                toks.push(win.iter().collect());
            }
        }
    }
    toks
}

fn score_text(tokens: &[String], title: &str, body: &str, hits: u32, boost: f32) -> f32 {
    if tokens.is_empty() {
        return 0.0;
    }
    let tl = title.to_lowercase();
    let bl = body.to_lowercase();
    let mut s = 0.0f32;
    for t in tokens {
        if tl.contains(t.as_str()) {
            s += 3.0;
        } else if bl.contains(t.as_str()) {
            s += 1.2;
        }
    }
    if s > 0.0 {
        s += (hits as f32).min(10.0) * 0.15 + boost;
    }
    s
}

pub fn recall_memories(
    capsules: &[(String, PathBuf)],
    intent: &str,
    top_k: usize,
) -> Vec<RecalledMemory> {
    let tokens = tokenize_query(intent);
    let mut results = Vec::new();
    for (slug, dir) in capsules {
        // 1. Procedures (highest operational value)
        for p in list_procedures(dir) {
            if p.status != "active" {
                continue;
            }
            let body = format!(
                "触发场景：{}\n步骤：{}\n验证：{}",
                p.trigger,
                p.steps.join(" → "),
                p.verify
            );
            let sc = score_text(&tokens, &p.title, &body, p.hits, 1.5);
            if sc > 0.0 {
                results.push(RecalledMemory {
                    capsule: slug.clone(),
                    kind: "procedure".to_string(),
                    id: p.id,
                    title: p.title,
                    body,
                    score: sc,
                });
            }
        }
        // 2. Decisions & Rejected Alternatives
        for d in list_decisions(dir) {
            if d.status != "active" {
                continue;
            }
            let rej = if d.rejected.is_empty() {
                String::new()
            } else {
                format!("\n⚠️ 已明确否决（严禁重提）：{}", d.rejected.join("；"))
            };
            let body = format!("理由：{}{}", d.reason, rej);
            let boost = if d.rejected.is_empty() { 0.8 } else { 1.6 };
            let sc = score_text(&tokens, &d.decision, &body, d.hits, boost);
            if sc > 0.0 {
                results.push(RecalledMemory {
                    capsule: slug.clone(),
                    kind: "decision".to_string(),
                    id: d.id,
                    title: d.decision,
                    body,
                    score: sc,
                });
            }
        }
        // 3. Pitfalls lines
        for (idx, line) in read_pitfalls(dir).lines().enumerate() {
            let t = line.trim();
            if !t.starts_with("- ") {
                continue;
            }
            let sc = score_text(&tokens, t, t, 0, 1.0);
            if sc > 0.0 {
                results.push(RecalledMemory {
                    capsule: slug.clone(),
                    kind: "pitfall".to_string(),
                    id: format!("pit-{}", idx + 1),
                    title: t.trim_start_matches("- ").chars().take(60).collect(),
                    body: t.trim_start_matches("- ").to_string(),
                    score: sc,
                });
            }
        }
        // 4. Habits
        if let Ok(habits) = list_active_habits(dir) {
            for h in habits {
                let sc = score_text(&tokens, &h.category, &h.text, 0, 0.3);
                if sc > 0.0 {
                    results.push(RecalledMemory {
                        capsule: slug.clone(),
                        kind: "habit".to_string(),
                        id: h.id,
                        title: h.category,
                        body: h.text,
                        score: sc,
                    });
                }
            }
        }
    }
    results.sort_by(|a, b| b.score.partial_cmp(&a.score).unwrap_or(std::cmp::Ordering::Equal));
    results.truncate(top_k.max(1));
    results
}

#[cfg(test)]
mod v52_tests {
    use super::*;

    #[test]
    fn test_procedure_decision_and_hybrid_recall() {
        let tmp = std::env::temp_dir().join(format!("orch_v52_mem_{}", make_short_id("t")));
        let _ = fs::create_dir_all(&tmp);
        upsert_procedure(
            &tmp,
            ProcedureItem {
                id: String::new(),
                title: "排查 Antigravity Skill YAML 报错".to_string(),
                trigger: "failed to parse frontmatter".to_string(),
                steps: vec!["检查 description 是否含未加引号的方括号".to_string()],
                verify: "cargo test 确认双引号转义".to_string(),
                tags: vec!["yaml".to_string()],
                status: "active".to_string(),
                hits: 2,
                last_hit_at: String::new(),
                created_at: String::new(),
                source: "test".to_string(),
            },
        )
        .unwrap();
        log_decision_rich(
            &tmp,
            "使用 rusqlite bundled 直读索引库",
            "跨平台零外部依赖",
            vec!["调用外部 sqlite3 CLI（Windows 缺失）".to_string()],
            "test",
        )
        .unwrap();

        let hits = recall_memories(&[("demo".to_string(), tmp.clone())], "YAML frontmatter 报错", 5);
        assert!(!hits.is_empty());
        assert_eq!(hits[0].kind, "procedure");

        let hits2 = recall_memories(&[("demo".to_string(), tmp.clone())], "sqlite3 Windows", 5);
        assert!(!hits2.is_empty());
        assert!(hits2[0].body.contains("已明确否决"));

        let tree = build_memory_tree(&tmp, "demo", "Qiuses/demo");
        assert!(tree.contains("memory/procedures.jsonl"));
        assert!(tmp.join(".orch-index.json").is_file());
        let _ = fs::remove_dir_all(&tmp);
    }
}
