//! Publish a coherent habit snapshot with one non-forced ref update.
//! Only hashes are journaled. An interrupted install resumes from verified remote bytes.
use super::*;
use crate::memory_merge::{self, EVENTS, HABITS};
use crate::memory_store::{acquire_lock, atomic_write};
use std::collections::BTreeMap;

const LOG: &str = "evolution/changelog.md";
const FILES: [&str; 3] = [EVENTS, HABITS, LOG];
const JOURNAL: &str = ".orchroam-habit-sync.json";
type Bodies = BTreeMap<String, String>;

#[derive(Serialize, Deserialize)]
struct Pending {
    before: Snapshot,
    after: Snapshot,
}

fn hashes(files: &Bodies) -> Snapshot {
    files.iter().map(|(name, data)| (name.clone(), digest(data.as_bytes()))).collect()
}

fn read_local(root: &Path) -> Result<Bodies, String> {
    let mut files = Bodies::new();
    for name in FILES {
        match fs::read_to_string(root.join(name)) {
            Ok(body) => { files.insert(name.into(), body); }
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("{name}: {e}")),
        }
    }
    Ok(files)
}

fn prefix<'a>(base: &Snapshot, path: &str, local: &'a str) -> Result<&'a str, String> {
    let Some(hash) = base.get(path) else { return Ok(""); };
    let mut ctx = ring::digest::Context::new(&ring::digest::SHA256);
    if digest(b"") == *hash { return Ok(""); }
    let mut end = 0;
    for line in local.split_inclusive('\n') {
        ctx.update(line.as_bytes());
        end += line.len();
        if B64.encode(ctx.clone().finish().as_ref()) == *hash {
            return Ok(&local[..end]);
        }
    }
    Err(format!("{path} 已改写旧记录，需手动合并"))
}

fn plan(base: &Snapshot, local: &Bodies, remote: &Bodies) -> Result<Bodies, String> {
    let (ours, theirs) = (hashes(local), hashes(remote));
    let mut result = remote.clone();
    let mut merged_events = false;
    for path in FILES {
        if path == HABITS && merged_events { continue; }
        if ours.get(path) == base.get(path) || ours.get(path) == theirs.get(path) {
            continue;
        }
        let body = local.get(path).ok_or_else(|| format!("不自动删除 {path}"))?;
        let next = if theirs.get(path) == base.get(path) {
            body.clone()
        } else {
            let other = remote.get(path).ok_or_else(|| format!("{path} 已在远端删除"))?;
            let original = prefix(base, path, body)?;
            match path {
                EVENTS => {
                    let (events, md) = memory_merge::events(original, body, other,
                        local.get(HABITS).ok_or("本地缺少习惯清单")?,
                        remote.get(HABITS).ok_or("远端缺少习惯清单")?)?;
                    result.insert(HABITS.into(), md);
                    merged_events = true;
                    events
                }
                LOG => memory_merge::changelog(original, body, other)?,
                _ => return Err(format!("{path} 已被两端修改")),
            }
        };
        result.insert(path.into(), next);
    }
    if local.keys().any(|k| !result.contains_key(k)) {
        return Err("远端删除了配套文件，请先检查".into());
    }
    if result.values().any(|s| s.len() > 1_000_000) {
        return Err("习惯文件超出免 Git 同步上限".into());
    }
    Ok(result)
}

fn sync(
    root: &Path, meta: &mut ApiSyncMeta,
    mut load: impl FnMut() -> Result<(String, String, Bodies), String>,
    publish: impl FnOnce(&str, &str, &Bodies) -> Result<(), String>,
) -> Result<usize, String> {
    let journal = root.join(JOURNAL);
    let local = read_local(root)?;
    let before = hashes(&local);
    let pending: Option<Pending> = if journal.try_exists().map_err(|e| e.to_string())? {
        Some(serde_json::from_slice(&fs::read(&journal).map_err(|e| e.to_string())?)
            .map_err(|_| "习惯恢复记录损坏，已保留工作副本")?)
    } else { None };
    if pending.is_none() && before.get(EVENTS) == meta.baseline.get(EVENTS) {
        return Ok(0);
    }
    let (head, tree, remote) = load()?;
    let target = if let Some(p) = pending.filter(|p| p.after == hashes(&remote)) {
        for key in FILES {
            if before.get(key) != p.before.get(key) && before.get(key) != p.after.get(key) {
                return Err("上次推送后本地又有改动，请先备份并核对习惯记录".into());
            }
        }
        remote
    } else {
        let target = plan(&meta.baseline, &local, &remote)?;
        if target != remote {
            let state = Pending { before: before.clone(), after: hashes(&target) };
            atomic_write(&journal, &serde_json::to_string(&state).map_err(|e| e.to_string())?)?;
            publish(&head, &tree, &target)?;
            if load()?.2 != target {
                return Err("远端习惯提交回读不一致，已保留本地变更".into());
            }
        }
        target
    };
    let _lock = acquire_lock(root)?;
    if read_local(root)? != local {
        return Err("推送期间习惯发生变化，已保留本地记录".into());
    }
    for (path, body) in &target {
        if local.get(path) != Some(body) { atomic_write(&root.join(path), body)?; }
    }
    meta.baseline.extend(hashes(&target));
    save_meta(root, meta)?;
    if journal.exists() { fs::remove_file(journal).map_err(|e| e.to_string())?; }
    Ok(target.len())
}

pub(super) fn push(root: &Path, meta: &mut ApiSyncMeta, token: &str) -> Result<usize, String> {
    let url = format!("https://api.github.com/repos/{}/{}", meta.owner, meta.repo);
    let branch = encode_path(&meta.branch);
    let source = meta.clone();
    let load = || {
        let commit = api_get_json(&format!("{url}/commits/{branch}"), Some(token))?;
        let head = commit["sha"].as_str().ok_or("缺少提交标识")?.to_owned();
        let tree = commit["commit"]["tree"]["sha"].as_str().ok_or("缺少文件树标识")?.to_owned();
        let mut pinned = source.clone();
        pinned.branch = head.clone();
        let mut files = Bodies::new();
        for path in FILES {
            if let Some((data, _)) = fetch_file_content_and_sha(&pinned, path, token)? {
                files.insert(path.into(), String::from_utf8(data).map_err(|e| e.to_string())?);
            }
        }
        Ok((head, tree, files))
    };
    let send = |method: &str, path: &str, body: Value| -> Result<Value, String> {
        ureq::request(method, &format!("{url}/git/{path}"))
            .set("User-Agent", "OrchRoam/5.2.1")
            .set("Authorization", &format!("Bearer {}", token.trim()))
            .send_json(body).map_err(friendly_http_err)?
            .into_json().map_err(|e| e.to_string())
    };
    sync(root, meta, load, |head, tree, target| {
        let entries: Vec<_> = target.iter().map(|(path, body)| json!({
            "path":path, "mode":"100644", "type":"blob", "content":body
        })).collect();
        let next = send("POST", "trees", json!({"base_tree":tree, "tree":entries}))?;
        let tree_id = next["sha"].as_str().ok_or("文件树创建失败")?;
        let commit = send("POST", "commits", json!({
            "message":"Sync OrchRoam habits", "tree":tree_id, "parents":[head]
        }))?;
        let sha = commit["sha"].as_str().ok_or("提交创建失败")?;
        send("PATCH", &format!("refs/heads/{branch}"), json!({"sha":sha, "force":false}))?;
        Ok(())
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::memory_store::{add_habit, list_active_habits, current_version};
    use std::cell::RefCell;

    #[test]
    fn concurrent_additions_resume_after_lost_ack_without_second_push() {
        let dir = std::env::temp_dir().join(format!("orch-habit-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let a = dir.join("a");
        let b = dir.join("b");
        fs::create_dir_all(a.join("evolution")).unwrap();
        fs::create_dir_all(b.join("evolution")).unwrap();
        fs::create_dir_all(b.join("memory")).unwrap();
        add_habit(&a, "test", "base", "seed", "a").unwrap();
        for p in FILES { fs::copy(a.join(p), b.join(p)).unwrap(); }
        let mut meta = ApiSyncMeta {
            owner:"test".into(), repo:"fixture".into(), branch:"main".into(),
            baseline:snapshot(&a).unwrap(), rows:record_baselines(&a),
        };
        save_meta(&a, &meta).unwrap();
        add_habit(&a, "test", "local", "test", "a").unwrap();
        add_habit(&b, "test", "remote", "test", "b").unwrap();
        let cloud = RefCell::new(read_local(&b).unwrap());
        let load = || Ok(("head".to_owned(), "tree".to_owned(), cloud.borrow().clone()));
        let result = sync(&a, &mut meta, load, |_, _, target| {
            assert_eq!(target.len(), 3);
            *cloud.borrow_mut() = target.clone();
            Err("lost response".into())
        });
        assert_eq!(result.unwrap_err(), "lost response");
        assert_eq!(current_version(&a), 2);
        assert!(a.join(JOURNAL).exists());
        // Simulate interruption halfway through installing confirmed files.
        fs::write(a.join(EVENTS), &cloud.borrow()[EVENTS]).unwrap();
        let mut restored = load_meta(&a).unwrap();
        sync(&a, &mut restored, load, |_, _, _| panic!("duplicate push")).unwrap();
        assert_eq!(current_version(&a), 3);
        assert_eq!(list_active_habits(&a).unwrap().len(), 3);
        assert_eq!(read_local(&a).unwrap(), *cloud.borrow());
        assert_eq!(cloud.borrow()[LOG].lines().count(), 3);
        assert!(api_changes(&a).unwrap().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn never_overwrite_a_manually_edited_habit_list() {
        let local = Bodies::from([(EVENTS.into(), "new".into()), (HABITS.into(), "local".into())]);
        let remote = Bodies::from([(HABITS.into(), "manual".into())]);
        assert!(plan(&Snapshot::new(), &local, &remote).is_err());
    }

    #[test]
    fn git_and_api_round_trip_through_one_repository() {
        // Use real Git objects as the backing store for the API transport.
        // Deliberately leave the Git client one commit behind the API writer.
        use crate::sync_guard::{git, push as git_push};
        let dir = std::env::temp_dir().join(format!("orch-cross-{}-{}", std::process::id(),
            chrono::Utc::now().timestamp_micros()));
        fs::create_dir(&dir).unwrap();
        git(&dir, &["init","--bare","origin.git"]).unwrap();
        git(&dir, &["clone","origin.git","client"]).unwrap();
        let client = dir.join("client");
        fs::create_dir_all(client.join("evolution")).unwrap();
        add_habit(&client, "test", "seed", "test", "initial").unwrap();
        git(&client, &["add", EVENTS, HABITS, LOG]).unwrap();
        git(&client, &["-c","user.name=test","-c","user.email=t@localhost","commit","-m","seed"]).unwrap();
        git(&client, &["push","-u","origin","HEAD"]).unwrap();
        let api = dir.join("api");
        fs::create_dir_all(api.join("memory")).unwrap();
        fs::create_dir_all(api.join("evolution")).unwrap();
        let bare = dir.join("origin.git");
        let load = || -> Result<_, String> {
            let mut files = Bodies::new();
            let head = git(&bare, &["rev-parse","HEAD"])?;
            for name in FILES {
                files.insert(name.into(), git(&bare, &["show", &format!("HEAD:{name}")])?);
            }
            Ok((head.trim().to_owned(), String::new(), files))
        };
        for (name, body) in load().unwrap().2 { fs::write(api.join(name), body).unwrap(); }
        let mut meta = ApiSyncMeta {
            owner:"fixture".into(), repo:"test".into(), branch:"main".into(),
            baseline:snapshot(&api).unwrap(), rows:record_baselines(&api),
        };
        add_habit(&client, "test", "git", "test", "git").unwrap();
        git_push(&client, "fixture").unwrap();
        add_habit(&api, "test", "api", "test", "api").unwrap();
        sync(&api, &mut meta, load, |head, _, contents| {
            git(&dir, &["clone","origin.git","bridge"])?;
            let bridge = dir.join("bridge");
            assert_eq!(git(&bridge, &["rev-parse","HEAD"])?.trim(), head);
            for (name, body) in contents { fs::write(bridge.join(name), body).unwrap(); }
            git_push(&bridge, "fixture")
        }).unwrap();
        assert!(api_changes(&api).unwrap().is_empty());
        add_habit(&client, "test", "back", "test", "git").unwrap();
        git_push(&client, "fixture").unwrap();
        git(&dir, &["clone","origin.git","fresh"]).unwrap();
        let fresh = dir.join("fresh");
        let texts: Vec<_> = list_active_habits(&fresh).unwrap().into_iter().map(|h| h.text).collect();
        assert_eq!(texts, ["seed","git","api","back"]);
        assert_eq!(current_version(&fresh), 4);
        fs::remove_dir_all(dir).unwrap();
    }
}
