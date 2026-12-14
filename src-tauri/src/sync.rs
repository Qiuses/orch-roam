use crate::{err, store::*, R};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{collections::BTreeSet, fs, path::Path};

// A successful publish must extend exactly the observed remote history.
pub trait Remote {
    fn latest(&self) -> R<Revision>;
    fn fetch(&self, id: &str) -> R<Vec<u8>>;
    fn commit(&self, dir: &Path, from: &Revision, to: &Tree) -> R<Revision>;
    fn advance(&self, old: &str, new: &str) -> R<()>;
    fn contains(&self, new: &str, actual: &str) -> R<bool>;
}
fn ensure(dir: &Path, remote: &impl Remote, e: &Entry) -> R<()> {
    if blob(dir, &e.sha)?.is_file() {
        return Ok(());
    }
    let b = remote.fetch(&e.sha)?;
    if oid(&b) != e.sha || b.len() != e.size as usize {
        return Err("远端文件校验失败".into());
    }
    remember(dir, &b)?;
    Ok(())
}
pub fn view_remote(dir: &Path, remote: &impl Remote) -> R<Revision> {
    let r = remote.latest()?;
    check_names(&r.items)?;
    save(&dir.join("remote.json"), &r)?;
    Ok(r)
}
pub fn download_file(dir: &Path, remote: &impl Remote, e: &Entry) -> R<Vec<u8>> {
    ensure(dir, remote, e)?;
    bytes(dir, e)
}
#[derive(Serialize, Deserialize)]
struct Conflict {
    path: String,
    base: Option<String>,
    incoming: Option<String>,
    cloud: Option<String>,
    from: String,
    onto: String,
}
fn capture(dir: &Path, path: &str, b: &Revision, l: &Tree, r: &Revision) -> R<(String, Entry)> {
    let copy = |map: &Tree| {
        map.get(path)
            .map(|v| bytes(dir, v).map(|s| B64.encode(s)))
            .transpose()
    };
    let c = Conflict {
        path: path.into(),
        base: copy(&b.items)?,
        incoming: copy(l)?,
        cloud: copy(&r.items)?,
        from: b.head.clone(),
        onto: r.head.clone(),
    };
    let content = serde_json::to_vec(&c).map_err(err)?;
    let e = remember(dir, &content)?;
    Ok((format!("{META}{}.json", e.sha), e))
}
fn conflict(dir: &Path, id: &str) -> R<Conflict> {
    if !valid_hash(id) {
        return Err("无效记录".into());
    }
    let data = read_live(dir, &format!("{META}{id}.json"), true)?.ok_or("分歧已处理或不存在")?;
    if oid(&data) != id {
        return Err("分歧原件已改变，请核对".into());
    }
    let c: Conflict = serde_json::from_slice(&data).map_err(err)?;
    allowed(&c.path, false)?;
    Ok(c)
}
pub fn pending(dir: &Path) -> R<Vec<Value>> {
    let folder = files(dir).join(".orchroam/conflicts");
    if !folder.is_dir() {
        return Ok(Vec::new());
    }
    if folder.is_symlink() || files(dir).join(".orchroam").is_symlink() {
        return Err("拒绝链接".into());
    }
    let mut rows = vec![];
    for f in fs::read_dir(folder).map_err(err)? {
        let p = f.map_err(err)?.path();
        if p.extension().and_then(|s| s.to_str()) != Some("json") {
            continue;
        }
        let id = p
            .file_stem()
            .and_then(|s| s.to_str())
            .ok_or("记录名称无效")?;
        let c = conflict(dir, id)?;
        rows.push(json!({"id":id,"path":c.path,"from":c.from,"onto":c.onto}));
    }
    Ok(rows)
}
fn decode(value: &Option<String>) -> R<Option<Vec<u8>>> {
    value
        .as_ref()
        .map(|s| B64.decode(s).map_err(err))
        .transpose()
}
pub fn stamp(b: &Option<Vec<u8>>) -> String {
    b.as_ref()
        .map(|s| oid(s))
        .unwrap_or_else(|| "absent".into())
}
pub fn describe(b: Option<Vec<u8>>) -> Value {
    match b {
        None => json!({"absent":true,"version":"absent"}),
        Some(bytes) => {
            let text = std::str::from_utf8(&bytes)
                .ok()
                .filter(|s| !s.contains('\0'));
            let preview = text.map(|s| s.chars().take(200000).collect::<String>());
            let hex = if text.is_none() {
                Some(
                    bytes
                        .iter()
                        .take(512)
                        .map(|x| format!("{x:02x} "))
                        .collect::<String>(),
                )
            } else {
                None
            };
            let image = if bytes.len() <= 4_000_000
                && (bytes.starts_with(b"\x89PNG")
                    || bytes.starts_with(&[255, 216, 255])
                    || bytes.starts_with(b"GIF8"))
            {
                Some(B64.encode(&bytes))
            } else {
                None
            };
            json!({"text":preview,"hex":hex,"image":image,"size":bytes.len(),"version":oid(&bytes),"truncated":preview.as_ref().is_some_and(|s|s.len()<bytes.len())})
        }
    }
}
pub fn inspect(dir: &Path, id: &str) -> R<Value> {
    let c = conflict(dir, id)?;
    let current = read_live(dir, &c.path, false)?;
    Ok(
        json!({"id":id,"path":c.path,"version":stamp(&current),"current":describe(current),"base":describe(decode(&c.base)?),"incoming":describe(decode(&c.incoming)?),"cloud":describe(decode(&c.cloud)?)}),
    )
}
pub fn resolve(
    dir: &Path,
    id: &str,
    expected: &str,
    choice: &str,
    content: Option<&str>,
) -> R<Value> {
    let c = conflict(dir, id)?;
    let p = safe(dir, &c.path, false)?;
    let current = read_live(dir, &c.path, false)?;
    if stamp(&current) != expected {
        return Err("文件又有变更，请重新读取后再整理".into());
    }
    let next = match choice {
        "incoming" => decode(&c.incoming)?,
        "cloud" => decode(&c.cloud)?,
        "current" => current.clone(),
        "merge" => {
            let s = content
                .filter(|s| !s.trim().is_empty() && s.len() <= LIMIT as usize)
                .ok_or("合并内容不能为空或超过 12 MiB")?;
            Some(s.as_bytes().to_vec())
        }
        _ => return Err("未指定处理方式".into()),
    };
    if next != current {
        match &next {
            Some(b) => write(&p, b)?,
            None => fs::remove_file(p).map_err(err)?,
        }
    }
    fs::remove_file(safe(dir, &format!("{META}{id}.json"), true)?).map_err(err)?;
    Ok(json!({"path":c.path,"version":stamp(&next),"saved":"local"}))
}

pub fn removed<'a>(b: &'a Tree, l: &Tree) -> Vec<&'a String> {
    b.keys()
        .filter(|k| !l.contains_key(*k) && !k.starts_with(META))
        .collect()
}
pub fn delta(a: &Tree, b: &Tree) -> Vec<String> {
    a.keys()
        .chain(b.keys())
        .filter(|k| a.get(*k) != b.get(*k))
        .cloned()
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect()
}
fn put(map: &mut Tree, k: &str, v: Option<&Entry>) {
    if let Some(e) = v {
        map.insert(k.into(), e.clone());
    } else {
        map.remove(k);
    }
}
fn combine(dir: &Path, b: &Revision, l: &Tree, r: &Revision) -> R<Tree> {
    let mut t = r.items.clone();
    for k in delta(&b.items, l) {
        let (a, ours, theirs) = (b.items.get(&k), l.get(&k), r.items.get(&k));
        if ours == theirs {
            continue;
        }
        if a == theirs {
            put(&mut t, &k, ours)
        } else {
            if k.starts_with(META) {
                return Err("分歧记录出现异常，已停止本次操作".into());
            }
            let (key, entry) = capture(dir, &k, b, l, r)?;
            t.insert(key, entry);
        }
    }
    check_names(&t)?;
    Ok(t)
}

#[derive(Serialize, Deserialize)]
struct Journal {
    before: Tree,
    after: Tree,
    baseline: Revision,
    parent: String,
    publish: bool,
}
fn apply(dir: &Path, j: &Journal) -> R<()> {
    // A power loss can leave an arbitrary prefix of these writes installed.
    // Never replace a subsequent edit from a local editor.
    for path in delta(&j.before, &j.after) {
        let p = safe(dir, &path, true)?;
        let cur = read_live(dir, &path, true)?;
        let id = cur.as_ref().map(|b| oid(b));
        if id.as_ref() == j.after.get(&path).map(|e| &e.sha) {
            continue;
        }
        if id.as_ref() != j.before.get(&path).map(|e| &e.sha) {
            return Err(format!(
                "同步期间 {path} 被改动，已保留。请备份改动并恢复该文件后重试"
            ));
        }
        match j.after.get(&path) {
            Some(e) => write(&p, &bytes(dir, e)?)?,
            None => fs::remove_file(p).map_err(err)?,
        }
    }
    save(&dir.join("base.json"), &j.baseline)?;
    save(&dir.join("remote.json"), &j.baseline)?;
    fs::remove_file(dir.join("transaction.json")).map_err(err)
}
fn recover(dir: &Path, server: &impl Remote) -> R<()> {
    let path = dir.join("transaction.json");
    if !path.exists() {
        return Ok(());
    }
    let j: Journal = load(&path)?;
    if j.publish {
        let r = server.latest()?;
        if r.head != j.baseline.head
            && (r.head == j.parent || !server.contains(&j.baseline.head, &r.head)?)
        {
            // No local install was attempted before the branch acknowledged this candidate.
            return fs::remove_file(path).map_err(err);
        }
    }
    apply(dir, &j)
}
pub fn run(dir: &Path, server: &impl Remote, mode: &str) -> R<Value> {
    run_checked(dir, server, mode, None)
}
pub fn run_checked(
    dir: &Path,
    server: &impl Remote,
    mode: &str,
    approved: Option<&str>,
) -> R<Value> {
    if !matches!(mode, "pull" | "push" | "both") {
        return Err("未知同步方式".into());
    }
    let _guard = lock(dir)?;
    let root = files(dir);
    if !root.exists() && dir.join("base.json").exists() {
        return Err("本地目录缺失，已停止同步以保护云端".into());
    }
    mkdir(&root)?;
    recover(dir, server)?;
    let b = baseline(dir)?;
    let l = scan(dir, &b.items, true)?;
    check_names(&l)?;
    if mode != "pull" {
        if let Some(expected) = approved {
            let deletions = removed(&b.items, &l);
            if !deletions.is_empty()
                && expected != oid(&serde_json::to_vec(&deletions).map_err(err)?)
            {
                return Err("本机删除清单待确认，请刷新并手动同步".into());
            }
        }
    }
    let changed = delta(&b.items, &l).len();
    for attempt in 0..3 {
        let mut r = view_remote(dir, server)?;
        if mode == "push" && b.head != r.head {
            return Err("云端版本已变动，请选择「立即同步」".into());
        }
        if mode == "pull" && changed > 0 && r.head != b.head {
            return Err("本地有修改，请选择「立即同步」合并双方版本".into());
        }
        if b.head.is_empty() && !l.is_empty() {
            return Err("本地存在无基准的文件，拒绝覆盖".into());
        }
        if !b.head.is_empty() && r.head != b.head && !server.contains(&b.head, &r.head)? {
            return Err("远端历史已改写。已保留本地副本，请核对分支。".into());
        }
        for e in r.items.values() {
            ensure(dir, server, e)?
        }
        let local = if mode == "pull" && changed > 0 {
            l.clone()
        } else {
            combine(dir, &b, &l, &r)?
        };
        let diff = delta(&r.items, &local);
        let publish = mode != "pull" && !diff.is_empty();
        let parent = r.head.clone();
        let received = delta(&l, &local).len();
        if publish {
            r = server.commit(dir, &r, &local)?;
        }
        if scan(dir, &b.items, false)? != l {
            return Err("本机有新改动，请重试".into());
        }
        let j = Journal {
            before: l.clone(),
            after: local,
            baseline: r.clone(),
            parent,
            publish,
        };
        save(&dir.join("transaction.json"), &j)?;
        if publish {
            let ack = server.advance(&j.parent, &r.head);
            let actual = server.latest()?;
            if actual.head != r.head {
                if actual.head == j.parent {
                    fs::remove_file(dir.join("transaction.json")).map_err(err)?;
                    return Err(ack.err().unwrap_or_else(|| "未确认写入，请稍后再试".into()));
                }
                if !server.contains(&r.head, &actual.head)? {
                    fs::remove_file(dir.join("transaction.json")).map_err(err)?;
                    if attempt < 2 {
                        continue;
                    }
                    return Err("其他设备仍在写入，未覆盖任何提交，请稍后重试".into());
                }
            }
            if actual.head == r.head && actual.items != r.items {
                return Err("远端文件校验失败，保留本机数据".into());
            }
        }
        apply(dir, &j)?;
        let leftovers = delta(&r.items, &scan(dir, &r.items, false)?).len();
        return Ok(
            json!({"head":r.head,"uploaded":if publish{diff.len()}else{0},"received":received,"pending":leftovers,"conflicts":pending(dir)?.len()}),
        );
    }
    Err("并发写入，请重试".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        cell::{Cell, RefCell},
        collections::HashMap,
    };
    struct Fake {
        head: RefCell<Revision>,
        revs: RefCell<HashMap<String, Revision>>,
        parents: RefCell<HashMap<String, String>>,
        objects: RefCell<HashMap<String, Vec<u8>>>,
        race: Cell<bool>,
        disconnect: Cell<i32>,
    }
    impl Fake {
        fn new() -> Self {
            Self {
                head: RefCell::new(Revision {
                    head: oid(b"initial"),
                    ..Default::default()
                }),
                revs: Default::default(),
                parents: Default::default(),
                objects: Default::default(),
                race: Cell::new(false),
                disconnect: Cell::new(0),
            }
        }
    }
    impl Remote for Fake {
        fn latest(&self) -> R<Revision> {
            if self.disconnect.get() == 2 {
                return Err("offline".into());
            }
            Ok(self.head.borrow().clone())
        }
        fn fetch(&self, id: &str) -> R<Vec<u8>> {
            Ok(self.objects.borrow()[id].clone())
        }
        fn commit(&self, d: &Path, r: &Revision, t: &Tree) -> R<Revision> {
            for e in t.values() {
                self.objects
                    .borrow_mut()
                    .insert(e.sha.clone(), bytes(d, e)?);
            }
            let h = oid(format!("{}{:?}", r.head, t).as_bytes());
            let rev = Revision {
                head: h.clone(),
                items: t.clone(),
                ..Default::default()
            };
            self.parents.borrow_mut().insert(h.clone(), r.head.clone());
            self.revs.borrow_mut().insert(h, rev.clone());
            Ok(rev)
        }
        fn advance(&self, old: &str, new: &str) -> R<()> {
            if self.race.replace(false) {
                let mut r = self.head.borrow_mut();
                self.parents
                    .borrow_mut()
                    .insert(oid(b"parallel"), r.head.clone());
                r.head = oid(b"parallel");
                let b = b"new";
                let id = oid(b);
                self.objects.borrow_mut().insert(id.clone(), b.to_vec());
                r.items.insert(
                    "parallel".into(),
                    Entry {
                        sha: id,
                        mode: "100644".into(),
                        size: 3,
                    },
                );
            }
            if self.head.borrow().head != old {
                return Err("stale".into());
            }
            self.head.replace(self.revs.borrow()[new].clone());
            if self.disconnect.get() == 1 {
                self.disconnect.set(2);
                return Err("ack lost".into());
            }
            Ok(())
        }
        fn contains(&self, a: &str, h: &str) -> R<bool> {
            let parents = self.parents.borrow();
            let mut cur = h;
            while cur != a {
                if let Some(next) = parents.get(cur) {
                    cur = next
                } else {
                    return Ok(false);
                }
            }
            Ok(true)
        }
    }
    fn putfile(d: &Path, p: &str, body: &str) {
        write(&files(d).join(p), body.as_bytes()).unwrap()
    }
    fn get(d: &Path, p: &str) -> String {
        fs::read_to_string(files(d).join(p)).unwrap()
    }
    #[test]
    fn three_machines_conflict_and_agent_resolution() -> R<()> {
        let tmp = tempfile::tempdir().unwrap();
        let r = Fake::new();
        let (a, b, c) = (
            &tmp.path().join("a"),
            &tmp.path().join("b"),
            &tmp.path().join("c"),
        );
        run(a, &r, "both")?;
        putfile(a, "资料/偏好.md", "v1");
        run(a, &r, "both")?;
        run(b, &r, "pull")?;
        putfile(a, "资料/偏好.md", "Mac");
        putfile(b, "资料/偏好.md", "Windows");
        putfile(a, "chat/a", "first");
        putfile(b, "chat/b", "second");
        run(a, &r, "both")?;
        assert!(run(b, &r, "push").is_err());
        assert_eq!(run(b, &r, "both")?["conflicts"], 1);
        run(c, &r, "both")?;
        assert_eq!(get(c, "chat/a"), "first");
        assert_eq!(get(c, "chat/b"), "second");
        assert_eq!(get(c, "资料/偏好.md"), "Mac");
        let list = pending(c)?;
        let id = list[0]["id"].as_str().unwrap();
        let info = inspect(c, id)?;
        assert_eq!(info["base"]["text"], "v1");
        assert_eq!(info["incoming"]["text"], "Windows");
        assert_eq!(info["cloud"]["text"], "Mac");
        assert!(resolve(c, id, "invalid", "merge", Some("bad")).is_err());
        resolve(
            c,
            id,
            info["version"].as_str().unwrap(),
            "merge",
            Some("Mac + Windows"),
        )?;
        run(c, &r, "both")?;
        for x in [a, b] {
            run(x, &r, "both")?;
            assert!(pending(x)?.is_empty());
            assert_eq!(get(x, "资料/偏好.md"), "Mac + Windows");
        }
        Ok(())
    }
    #[test]
    fn race_lost_ack_and_restart() -> R<()> {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        let r = Fake::new();
        run(d, &r, "pull")?;
        putfile(d, "race.txt", "live");
        r.race.set(true);
        run(d, &r, "both")?;
        assert_eq!(get(d, "parallel"), "new");
        assert_eq!(get(d, "race.txt"), "live");
        putfile(d, "new", "recover");
        r.disconnect.set(1);
        assert!(run(d, &r, "both").is_err());
        assert!(d.join("transaction.json").exists());
        r.disconnect.set(0);
        let rev = r.latest()?.head;
        run(d, &r, "both")?;
        assert_eq!(rev, r.latest()?.head);
        assert_eq!(get(d, "new"), "recover");
        Ok(())
    }
    #[test]
    fn delete_vs_edit_and_secret_exclusions() -> R<()> {
        let t = tempfile::tempdir().unwrap();
        let r = Fake::new();
        let a = t.path();
        let other = tempfile::tempdir().unwrap();
        let b = other.path();
        run(a, &r, "both")?;
        putfile(a, "story", "v1");
        putfile(a, ".env", "skip");
        run(a, &r, "both")?;
        run(b, &r, "pull")?;
        assert!(!files(b).join(".env").exists());
        putfile(b, "story", "edit");
        fs::remove_file(files(a).join("story")).unwrap();
        assert!(run_checked(a, &r, "both", Some("")).is_err());
        run(a, &r, "both")?;
        run(b, &r, "both")?;
        run(a, &r, "pull")?;
        let l = pending(a)?;
        let id = l[0]["id"].as_str().unwrap();
        assert_eq!(inspect(a, id)?["cloud"]["absent"], true);
        resolve(a, id, "absent", "incoming", None)?;
        assert_eq!(get(a, "story"), "edit");
        assert!(safe(a, "../test", false).is_err());
        assert!(safe(a, ".git/config", false).is_err());
        Ok(())
    }
}
