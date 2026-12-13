//! Resolve a rejected non-fast-forward push in a private Git index.
//! No checkout or working-tree changes until the entire merge succeeds.
use crate::{memory_merge as memory, roam_ops::run_git_with_token, sync_guard::git};
use std::{collections::{BTreeMap, BTreeSet}, fs, io::Write, path::{Path, PathBuf}, process::{Command, Stdio}};

type Tree = BTreeMap<String, (String, String)>;

fn tree(root: &Path, rev: &str) -> Result<Tree, String> {
    git(root, &["ls-tree", "-rz", rev])?.split_terminator('\0').map(|line| {
        let (meta, path) = line.split_once('\t').ok_or("文件树格式异常")?;
        let mut fields = meta.split_whitespace();
        let mode = fields.next().ok_or("缺少文件模式")?;
        let hash = fields.nth(1).ok_or("缺少文件摘要")?;
        Ok((path.to_owned(), (mode.to_owned(), hash.to_owned())))
    }).collect()
}

struct Index {
    root: PathBuf,
    relative: PathBuf,
}
impl Drop for Index {
    fn drop(&mut self) { let _ = fs::remove_file(self.root.join(&self.relative)); }
}

impl Index {
    fn run(&self, root: &Path, args: &[&str], input: &[u8]) -> Result<String, String> {
        let mut child = Command::new("git").current_dir(root).env("GIT_INDEX_FILE", &self.relative)
            .args(args).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped())
            .spawn().map_err(|e| e.to_string())?;
        let written = child.stdin.take().unwrap().write_all(input);
        let output = child.wait_with_output().map_err(|e| e.to_string())?;
        if !output.status.success() { return Err(String::from_utf8_lossy(&output.stderr).into_owned()); }
        written.map_err(|e| e.to_string())?;
        String::from_utf8(output.stdout).map_err(|e| e.to_string())
    }
}

fn markdown(base: &str, left: &str, right: &str) -> Result<String, String> {
    if base.is_empty() { return Err("两边独立创建了同名文档".into()); }
    let dir = std::env::temp_dir().join(crate::jobs::gen_id("orch-text-merge"));
    let mut make = fs::DirBuilder::new();
    #[cfg(unix)] { use std::os::unix::fs::DirBuilderExt; make.mode(0o700); }
    make.create(&dir).map_err(|e| e.to_string())?;
    struct Scratch(PathBuf);
    impl Drop for Scratch { fn drop(&mut self) { let _ = fs::remove_dir_all(&self.0); } }
    let _cleanup = Scratch(dir.clone());
    for (name, text) in [("base", base),("left",left),("right",right)] {
        fs::write(dir.join(name),text).map_err(|e| e.to_string())?;
    }
    git(&dir, &["merge-file", "-p", "left", "base", "right"])
        .map_err(|_| "两端修改重叠，保留各自版本，请手动合并".into())
}

pub fn reconcile(root: &Path, token: &str) -> Result<(), String> {
    integrate(root, token).map(|_| ())
}

pub fn integrate(root: &Path, token: &str) -> Result<String, String> {
    let branch = git(root, &["symbolic-ref", "HEAD"])?;
    let fetch = run_git_with_token(&["fetch", "--no-tags", "origin", branch.trim()], token, Some(root))?;
    if !fetch.status.success() { return Err("无法读取远端分支".into()); }
    let local = git(root, &["rev-parse", "HEAD"])?;
    let remote = git(root, &["rev-parse", "FETCH_HEAD"])?;
    let (local, remote) = (local.trim(), remote.trim());
    if local == remote { return Ok(remote.into()); }
    let bases = git(root, &["merge-base", "--all", local, remote])
        .map_err(|_| "无法确认共同历史，已保留两端版本。请检查分支。")?;
    if bases.trim() == remote { return Ok(remote.into()); }
    if bases.trim() == local {
        git(root, &["merge", "--ff-only", "--no-overwrite-ignore", remote])?;
        return Ok(remote.into());
    }
    if bases.lines().count() != 1 {
        return Err("无法确定唯一的分歧起点".into());
    }
    let (b, l, r) = (tree(root, bases.trim())?, tree(root, local)?, tree(root, remote)?);
    // Git runs in root. A relative index avoids Windows verbatim path prefixes
    // produced by canonicalize(), which Git for Windows rejects when locking.
    let index = Index {
        root: root.to_path_buf(),
        relative: PathBuf::from(".git").join(format!("orch-merge-{}-{}",
            std::process::id(), chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0))),
    };
    index.run(root, &["read-tree", remote], &[])?;
    let read = |t: &Tree, path: &str| match t.get(path) {
        None => Ok(String::new()),
        Some((mode, hash)) if mode == "100644" => git(root, &["cat-file", "blob", hash]),
        _ => Err(format!("不支持自动合并特殊文件 {path}")),
    };
    let mut resolved = BTreeMap::new();
    let both = |p: &str| l.get(p) != b.get(p) && r.get(p) != b.get(p) && l.get(p) != r.get(p);
    if both(memory::EVENTS) {
        if !l.contains_key(memory::EVENTS) || !r.contains_key(memory::EVENTS) {
            return Err("事件文件被删除".into());
        }
        let (events, md) = memory::events(
            &read(&b, memory::EVENTS)?, &read(&l, memory::EVENTS)?, &read(&r, memory::EVENTS)?,
            &read(&l, memory::HABITS)?, &read(&r, memory::HABITS)?)?;
        resolved.insert(memory::EVENTS, events);
        resolved.insert(memory::HABITS, md);
    }
    let names = b.keys().chain(l.keys()).chain(r.keys()).map(String::as_str).collect::<BTreeSet<_>>();
    for path in names {
        if !resolved.contains_key(path) && (l.get(path) == b.get(path) || l.get(path) == r.get(path)) {
            continue;
        }
        if both(path) && !resolved.contains_key(path) {
            if !l.contains_key(path) || !r.contains_key(path) {
                return Err(format!("{path} 存在删除与编辑冲突"));
            }
            let combine = match path {
                "memory/decisions.jsonl" | "memory/procedures.jsonl" => memory::records,
                "evolution/changelog.md" => memory::changelog,
                "sessions/index.json" => crate::sessions::merge_index,
                _ if path.ends_with(".md") && path != memory::HABITS => markdown,
                _ => return Err(format!("两端都修改了 {path}，请手动处理")),
            };
            let text = combine(&read(&b, path)?, &read(&l, path)?, &read(&r, path)?)
                .map_err(|e| format!("{path}：{e}"))?;
            resolved.insert(path, text);
        }
        let entry = if let Some(contents) = resolved.remove(path) {
            let hash = index.run(root, &["hash-object", "-w", "--stdin"], contents.as_bytes())?;
            Some(("100644".to_string(), hash.trim().to_string()))
        } else {
            l.get(path).cloned()
        };
        if let Some((mode, hash)) = entry {
            index.run(root, &["update-index", "--add", "--cacheinfo", &mode, &hash, path], &[])?;
        } else {
            index.run(root, &["update-index", "--force-remove", "--", path], &[])?;
        }
    }
    let merged = index.run(root, &["write-tree"], &[])?;
    let commit = git(root, &["-c", "user.name=OrchRoam", "-c", "user.email=orch-roam@localhost",
        "commit-tree", merged.trim(), "-p", local, "-p", remote, "-m", "Merge independent OrchRoam changes"])?;
    if git(root, &["rev-parse", "HEAD"])?.trim() != local
        || !git(root, &["status", "--porcelain", "-uno"])?.is_empty() {
        return Err("同步期间本地仓库发生变化，请重试".into());
    }
    git(root, &["merge", "--ff-only", "--no-overwrite-ignore", commit.trim()])?;
    Ok(remote.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{memory_store as store, sync_guard::{push, pending}};

    #[test]
    fn markdown_merges_distant_edits_and_refuses_overlaps() {
        let base = "one\n2\n3\n4\n5\n6\n7\nend\n";
        let l = base.replace("one","local");
        let r = base.replace("end","remote");
        assert_eq!(markdown(base,&l,&r).unwrap(),l.replace("end","remote"));
        assert!(markdown(base,&l,&base.replace("one","other")).is_err());
    }

    #[test]
    fn two_devices_merge_and_a_fresh_checkout_reads_both() {
        let dir = std::env::temp_dir().join(format!("orch-devices-{}-{}", std::process::id(), chrono::Utc::now().timestamp_micros()));
        fs::create_dir(&dir).unwrap();
        git(&dir, &["init", "--bare", "remote.git"]).unwrap();
        git(&dir, &["clone", "remote.git", "a"]).unwrap();
        let a = dir.join("a");
        let b = dir.join("b");
        let c = dir.join("c");
        fs::create_dir(a.join("evolution")).unwrap();
        store::add_habit(&a, "test", "initial", "seed", "a").unwrap();
        git(&a, &["add", memory::EVENTS, memory::HABITS, "evolution/changelog.md"]).unwrap();
        git(&a, &["-c", "user.name=test", "-c", "user.email=test@localhost", "commit", "-m", "base"]).unwrap();
        git(&a, &["push", "-u", "origin", "HEAD"]).unwrap();
        git(&dir, &["clone", "--depth", "1", "--no-local", "remote.git", "b"]).unwrap();
        for (root, name) in [(&a, "alpha"), (&b, "beta")] {
            store::add_habit(root, "test", name, "reason", name).unwrap();
            store::log_decision_rich(root, name, "why", vec![], name).unwrap();
        }
        fs::write(a.join("PROJECT.md"), "A").unwrap();
        fs::write(b.join("PROFILE.md"), "B").unwrap();
        push(&a, "test").unwrap();
        push(&b, "test").unwrap();
        assert!(pending(&b).unwrap().is_empty());
        git(&dir, &["clone", "remote.git", "c"]).unwrap();
        let events = store::read_events_raw(&c.join(memory::EVENTS)).unwrap();
        assert_eq!(events.iter().map(|e| e.ver).collect::<Vec<_>>(), [1, 2, 3]);
        assert_eq!(events.iter().map(|e| e.text.as_str()).collect::<Vec<_>>(), ["initial", "alpha", "beta"]);
        assert_eq!(store::list_decisions(&c).len(), 2);
        // A checkout may use CRLF even though the committed blob uses LF.
        let checked_out = fs::read_to_string(c.join(memory::HABITS)).unwrap();
        let expected = store::habits_markdown(&events);
        assert_eq!(checked_out.replace("\r\n", "\n"), expected);
        assert_eq!(git(&c, &["show", "HEAD:memory/habits.md"]).unwrap(), expected);
        assert_eq!(fs::read_to_string(c.join("evolution/changelog.md")).unwrap().lines().count(), 3);
        assert_eq!(fs::read_to_string(c.join("PROJECT.md")).unwrap(), "A");
        assert_eq!(fs::read_to_string(c.join("PROFILE.md")).unwrap(), "B");
        fs::write(b.join("PROJECT.md"), "local").unwrap();
        fs::write(c.join("PROJECT.md"), "remote").unwrap();
        push(&c, "test").unwrap();
        assert!(push(&b, "test").unwrap_err().contains("PROJECT.md"));
        assert_eq!(fs::read_to_string(b.join("PROJECT.md")).unwrap(), "local");
        assert_eq!(git(&dir, &["--git-dir=remote.git", "show", "HEAD:PROJECT.md"]).unwrap(), "remote");
        assert!(!pending(&b).unwrap().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }
}
