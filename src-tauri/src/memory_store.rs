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
