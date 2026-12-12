//! Conservative three-way merges for the files written by memory_store.
use crate::sync_guard::{digest, Snapshot};
use crate::memory_store::{habits_markdown, MemoryEvent};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub const EVENTS: &str = "memory/events.jsonl";
pub const HABITS: &str = "memory/habits.md";

fn parse(body: &str) -> Result<Vec<Value>, String> {
    let mut ids = BTreeSet::new();
    body.lines().filter(|s| !s.trim().is_empty()).map(|line| {
        let row: Value = serde_json::from_str(line).map_err(|e| e.to_string())?;
        let id = row["id"].as_str().filter(|id| !id.trim().is_empty()).ok_or("记录缺少 ID")?;
        if !ids.insert(id.to_owned()) {
            return Err(format!("记录 ID 重复：{id}"));
        }
        Ok(row)
    }).collect()
}

fn encode(rows: &[Value]) -> String {
    let mut body = String::new();
    for row in rows {
        body.push_str(&row.to_string());
        body.push('\n');
    }
    body
}

fn indexed(rows: &[Value]) -> BTreeMap<&str, &Value> {
    rows.iter().map(|r| (r["id"].as_str().unwrap(), r)).collect()
}

// Decisions and procedures are editable. A deletion only wins over an unchanged row.
pub fn records(base: &str, local: &str, remote: &str) -> Result<String, String> {
    records_from_hashes(&record_hashes(base)?, local, remote)
}

fn fingerprint(row: &Value) -> String {
    digest(row.to_string().as_bytes())
}

pub fn record_hashes(body: &str) -> Result<Snapshot, String> {
    Ok(parse(body)?.iter().map(|row| (row["id"].as_str().unwrap().to_owned(), fingerprint(row))).collect())
}

pub fn records_from_hashes(before: &Snapshot, local: &str, remote: &str) -> Result<String, String> {
    let (l, r) = (parse(local)?, parse(remote)?);
    let (ours, theirs) = (indexed(&l), indexed(&r));
    let mut seen = BTreeSet::new();
    let mut merged = Vec::new();
    for row in r.iter().chain(&l) {
        let id = row["id"].as_str().unwrap();
        if !seen.insert(id) { continue; }
        let (old, left, right) = (before.get(id), ours.get(id), theirs.get(id));
        let choice = if left == right || left.map(|row| fingerprint(row)).as_ref() == old {
            right
        } else if right.map(|row| fingerprint(row)).as_ref() == old {
            left
        } else {
            return Err(format!("同一记录被两端修改或删除：{id}"));
        };
        if let Some(item) = choice {
            merged.push((*item).clone());
        }
    }
    Ok(encode(&merged))
}

fn validated(rows: &[Value]) -> Result<Vec<MemoryEvent>, String> {
    let mut last = 0;
    rows.iter().map(|row| {
        let event: MemoryEvent = serde_json::from_value(row.clone()).map_err(|e| e.to_string())?;
        if event.ver <= last || event.ts.get(..10).is_none()
            || !matches!(event.op.as_str(), "add" | "delete" | "supersede")
            || (event.op != "add" && event.target_id.as_deref().unwrap_or("").is_empty()) {
            return Err(format!("事件格式或顺序异常：{}", event.id));
        }
        last = event.ver;
        Ok(event)
    }).collect()
}

// Keep existing remote versions stable. Only assign new versions to local additions.
pub fn events(base: &str, local: &str, remote: &str, local_md: &str, remote_md: &str)
    -> Result<(String, String), String>
{
    let (b, l, mut r) = (parse(base)?, parse(local)?, parse(remote)?);
    if !l.starts_with(&b) || !r.starts_with(&b) {
        return Err("事件历史被改写".into());
    }
    let left = validated(&l)?;
    let right = validated(&r)?;
    if habits_markdown(&left) != local_md || habits_markdown(&right) != remote_md {
        return Err("习惯清单含独立编辑，无法按事件重建".into());
    }
    let mut ver = right.last().map_or(0, |ev| ev.ver);
    let remote_new = &right[b.len()..];
    let existing = indexed(&r);
    let mut additions = Vec::new();
    for (row, ev) in l.iter().zip(&left).skip(b.len()) {
        let mut new = row.clone();
        if let Some(other) = existing.get(ev.id.as_str()) {
            new["ver"] = other["ver"].clone();
            if &new != *other { return Err(format!("事件 ID 冲突：{}", ev.id)); }
            continue;
        }
        if remote_new.iter().any(|other|
            (ev.target_id.is_some() && ev.target_id == other.target_id)
            || (!ev.text.is_empty() && ev.text == other.text)) {
            return Err("两端修改了同一习惯，请手动确认".into());
        }
        ver = ver.checked_add(1).ok_or("事件版本溢出")?;
        new["ver"] = Value::from(ver);
        additions.push(new);
    }
    r.extend(additions);
    let md = habits_markdown(&validated(&r)?);
    Ok((encode(&r), md))
}

pub fn changelog(base: &str, local: &str, remote: &str) -> Result<String, String> {
    let suffix = local.strip_prefix(base).ok_or("本地日志历史已改写")?;
    if !remote.starts_with(base) || !remote.ends_with('\n') || !suffix.ends_with('\n')
        || !suffix.lines().all(|l| l.starts_with("| ") && l.ends_with(" |")) {
        return Err("日志不是独立追加".into());
    }
    Ok(format!("{remote}{suffix}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn independent_edits_and_deletions_are_preserved() {
        let base = "{\"id\":\"a\"}\n{\"id\":\"b\"}\n";
        let local = "{\"id\":\"a\",\"hits\":2}\n";
        let remote = format!("{base}{{\"id\":\"c\"}}\n");
        let merged = records(base, local, &remote).unwrap();
        assert_eq!(parse(&merged).unwrap(), parse(&format!("{local}{{\"id\":\"c\"}}\n")).unwrap());
        assert_eq!(records(base, local, &merged).unwrap(), merged);
    }

    #[test]
    fn ambiguous_rows_stop_the_merge() {
        let base = r#"{"id":"a"}"#;
        let edited = r#"{"id":"a","hits":1}"#;
        for other in ["", "invalid", "{}", r#"{"id":"a","hits":2}"#] {
            assert!(records(base, edited, other).is_err());
        }
        assert!(records(base, &format!("{base}\n{base}"), edited).is_err());
    }

    #[test]
    fn conflicting_habit_updates_are_rejected() {
        let line = |id: &str, text: &str| serde_json::json!({
            "id":id, "ts":"2026-01-01", "ver":1, "op":"supersede",
            "category":"test", "text":text, "target_id":"original"
        }).to_string();
        let md = |s: &str| habits_markdown(&validated(&parse(s).unwrap()).unwrap());
        let a = line("a", "first");
        for b in [line("a", "second"), line("b", "second")] {
            assert!(events("", &a, &b, &md(&a), &md(&b)).is_err());
        }
        assert!(events("", &a, &a, "edited markdown", &md(&a)).is_err());
    }
}
