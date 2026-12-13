//! Shared scope and fail-closed change detection for disposable worktrees.
use std::{collections::BTreeMap, fs, path::Path, process::Command};

const ROOTS: &[&str] = &[
    "capsule.json", "orchestration.json", ".orch-index.json", "PROFILE.md",
    "PROJECT.md", "ROADMAP.md", "STYLE_GUIDE.md", "TOPICS.md", "SOURCES.md",
    "SYNTHESIS.md", "memory", "evolution", "extensions", "sessions", "conversations",
];

pub type Snapshot = BTreeMap<String, String>;

pub fn digest(bytes: &[u8]) -> String {
    use ring::digest::{digest, SHA256};
    use base64::{Engine, engine::general_purpose::STANDARD};
    STANDARD.encode(digest(&SHA256, bytes).as_ref())
}

pub fn snapshot(root: &Path) -> Result<Snapshot, String> {
    fn visit(root: &Path, path: &Path, out: &mut Snapshot) -> Result<(), String> {
        let meta = path.symlink_metadata().map_err(|e| e.to_string())?;
        if meta.is_dir() {
            for entry in fs::read_dir(path).map_err(|e| e.to_string())? {
                visit(root, &entry.map_err(|e| e.to_string())?.path(), out)?;
            }
        } else if meta.is_file() {
            let rel = path.strip_prefix(root).map_err(|e| e.to_string())?
                .to_str().ok_or("文件名不是 UTF-8")?.replace(std::path::MAIN_SEPARATOR, "/");
            if rel != "memory/.mem.lock" {
                out.insert(rel, digest(&fs::read(path).map_err(|e| e.to_string())?));
            }
        } else {
            return Err(format!("无法确认特殊文件：{}", path.display()));
        }
        Ok(())
    }
    let mut out = Snapshot::new();
    for name in ROOTS {
        let p = root.join(name);
        if p.try_exists().map_err(|e| e.to_string())? || p.is_symlink() {
            visit(root, &p, &mut out)?;
        }
    }
    Ok(out)
}

pub(crate) fn git(root: &Path, args: &[&str]) -> Result<String, String> {
    let out = Command::new("git").current_dir(root).args(args).output()
        .map_err(|e| format!("无法执行 Git：{e}"))?;
    if !out.status.success() {
        return Err(format!("Git {} 失败，保留工作副本：{}", args[0], String::from_utf8_lossy(&out.stderr)));
    }
    String::from_utf8(out.stdout).map_err(|e| e.to_string())
}

fn git_changes(root: &Path) -> Result<Vec<String>, String> {
    let mut args = vec!["status", "--porcelain=v1", "-z", "--no-renames", "-uall", "--"];
    args.extend_from_slice(ROOTS);
    args.push(":(exclude)memory/.mem.lock");
    let status = git(root, &args)?;
    Ok(status.split_terminator('\0').map(str::to_owned).collect())
}

pub fn pending(root: &Path) -> Result<Vec<String>, String> {
    if !root.join(".git").is_dir() {
        return crate::github_api::api_changes(root);
    }
    check_archives(root)?;
    let mut files = git_changes(root)?;
    // A rejected push leaves a clean worktree with an unpushed commit.
    if git(root, &["rev-parse", "HEAD"])? != git(root, &["rev-parse", "@{upstream}"])? {
        files.push("待确认的 Git 提交".into());
    }
    Ok(files)
}

fn check_archives(root: &Path) -> Result<(), String> {
    // Ignored chat files must never be reported as successfully archived.
    let ignored = git(root, &["ls-files", "-z", "--others", "--ignored", "--exclude-standard", "--", "sessions", "conversations"])?;
    if ignored.split_terminator('\0').any(|p| p.ends_with(".jsonl.gz") || p.ends_with(".md") || p == "sessions/index.json") {
        return Err("有会话归档被 Git 忽略。请检查仓库忽略规则，未推送或清理。".into());
    }
    Ok(())
}

fn checkpoint(root: &Path) -> Result<(), String> {
    check_archives(root)?;
    let changes = git_changes(root)?;
    if !changes.is_empty() {
        let paths: Vec<_> = changes.iter().map(|s| s.get(3..).ok_or("Git 文件状态异常"))
            .collect::<Result<_, _>>()?;
        let mut add = vec!["--literal-pathspecs", "add", "-A", "--"];
        add.extend_from_slice(&paths);
        git(root, &add)?;
        let mut commit = vec!["--literal-pathspecs", "-c", "user.name=OrchRoam",
            "-c", "user.email=orch-roam@localhost", "commit", "--only", "-m",
            "chore(memory): sync via OrchRoam", "--"];
        commit.extend_from_slice(&paths);
        git(root, &commit)?;
    }
    Ok(())
}

pub fn push(root: &Path, token: &str) -> Result<(), String> {
    checkpoint(root)?;
    send_commit(root, token, true)
}

fn send_commit(root: &Path, token: &str, merge_rejection: bool) -> Result<(), String> {
    let send = || crate::roam_ops::run_git_with_token(
        &["push", "--porcelain", "origin", "HEAD"], token, Some(root));
    let mut result = send()?;
    // Do not retry authentication errors, policy failures or transport failures.
    if merge_rejection && !result.status.success() && String::from_utf8_lossy(&result.stdout)
        .lines().any(|line| line.starts_with("!\t") && line.contains("[rejected]")) {
        crate::git_merge::reconcile(root, token)
            .map_err(|e| format!("自动合并已停止，保留本地提交：{e}"))?;
        result = send()?;
    }
    if !result.status.success() {
        return Err(format!("推送失败，已保留本地提交，请检查网络或远端分歧：{}",
            String::from_utf8_lossy(&result.stderr)));
    }
    verify_head(root, token)?;
    Ok(())
}

fn verify_head(root: &Path, token: &str) -> Result<String, String> {
    let branch = git(root, &["symbolic-ref", "HEAD"])?;
    let head = git(root, &["rev-parse", "HEAD"])?;
    let result = crate::roam_ops::run_git_with_token(
        &["ls-remote", "--exit-code", "--refs", "origin", branch.trim()], token, Some(root))?;
    if !result.status.success() || String::from_utf8_lossy(&result.stdout)
        .split_whitespace().next() != Some(head.trim()) {
        return Err("无法确认远端分支已指向本地提交。请重试双向同步，已保留工作副本。".into());
    }
    Ok(head.trim().to_string())
}

#[derive(Clone, Copy, serde::Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Direction { Upload, Download, Both }

#[derive(serde::Serialize)]
pub struct Receipt {
    pub revision: String,
    pub pending: usize,
    pub message: String,
}

pub fn synchronize_git(root: &Path, token: &str, direction: Direction) -> Result<Receipt, String> {
    let before = git(root, &["rev-parse", "HEAD"])?;
    checkpoint(root)?;
    let mut remote = String::new();
    if direction != Direction::Upload {
        remote = crate::git_merge::integrate(root, token)?;
    }
    let local = git(root, &["rev-parse", "HEAD"])?;
    if direction != Direction::Download {
        if local.trim() != remote {
            send_commit(root, token, false)
                .map_err(|e| format!("未能确认上传。云端有更新时请选双向同步。{e}"))?;
            remote = local.trim().to_string();
        } else {
            remote = verify_head(root, token)?;
        }
    }
    let remaining = pending(root)?.len();
    if direction != Direction::Download && remaining != 0 {
        return Err("同步期间本地又有改动，请重新同步。".into());
    }
    let message = match direction {
        Direction::Download if remaining > 0 => "已合入云端版本。本地改动仍待上传，未向云端写入。",
        Direction::Download => "已拉取并核对云端版本，未向云端写入。",
        Direction::Upload => "已核对上传结果，本地与远端提交一致。",
        Direction::Both if local == before && local.trim() == remote => "已完成双向核对，当前版本一致。",
        _ => "已完成双向同步，本地与远端提交一致。",
    };
    Ok(Receipt { revision: remote, pending: remaining, message: message.into() })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn live_sync_handles_clean_pull_two_writers_and_conflicts() {
        let dir = std::env::temp_dir().join(crate::jobs::gen_id("live-sync"));
        fs::create_dir_all(&dir).unwrap();
        git(&dir, &["init", "--bare", "remote.git"]).unwrap();
        git(&dir, &["clone", "remote.git", "a"]).unwrap();
        let a = dir.join("a");
        let b = dir.join("b");
        fs::write(a.join("PROJECT.md"), "initial").unwrap();
        git(&a, &["add", "PROJECT.md"]).unwrap();
        git(&a, &["-c", "user.name=test", "-c", "user.email=test@localhost", "commit", "-m", "seed"]).unwrap();
        git(&a, &["push", "-u", "origin", "HEAD"]).unwrap();
        git(&dir, &["clone", "--depth", "1", "--no-local", "remote.git", "b"]).unwrap();
        let run = |root: &Path, op| synchronize_git(root, "fixture", op);
        let text = "# Example\n\nNew conversation";
        let rel = crate::sessions::import_dialogue(&a, text).unwrap();
        let seed = git(&a, &["rev-parse","HEAD"]).unwrap();
        assert!(crate::chat_capture::verify_archive(&a,&rel,seed.trim(),"fixture").is_err());
        let upload = run(&a,Direction::Upload).unwrap();
        crate::chat_capture::verify_archive(&a,&rel,&upload.revision,"fixture").unwrap();
        fs::write(a.join(&rel),"changed").unwrap();
        assert!(crate::chat_capture::verify_archive(&a,&rel,&upload.revision,"fixture").is_err());
        fs::write(a.join(&rel),text).unwrap();
        assert_eq!(upload.pending,0);
        assert_eq!(run(&b,Direction::Download).unwrap().revision,upload.revision);
        assert_eq!(fs::read_to_string(b.join(&rel)).unwrap().replace("\r\n","\n"),text);
        fs::write(a.join("PROFILE.md"), "profile").unwrap();
        let published = run(&a,Direction::Both).unwrap();
        fs::write(b.join("ROADMAP.md"), "local").unwrap();
        assert!(run(&b,Direction::Download).unwrap().pending > 0);
        assert_eq!(git(&dir,&["--git-dir=remote.git","rev-parse","HEAD"]).unwrap().trim(),published.revision);
        assert_eq!(fs::read_to_string(b.join("PROFILE.md")).unwrap(),"profile");
        let both = run(&b,Direction::Both).unwrap();
        assert_eq!(run(&a,Direction::Both).unwrap().revision,both.revision);
        assert_eq!(fs::read_to_string(a.join("ROADMAP.md")).unwrap(),"local");
        fs::write(a.join("PROJECT.md"),"first").unwrap();
        fs::write(b.join("PROJECT.md"),"second").unwrap();
        run(&a,Direction::Upload).unwrap();
        assert!(run(&b,Direction::Upload).is_err());
        assert!(run(&b,Direction::Both).err().unwrap().contains("PROJECT.md"));
        assert_eq!(fs::read_to_string(b.join("PROJECT.md")).unwrap(),"second");
        assert_eq!(git(&dir,&["--git-dir=remote.git","show","HEAD:PROJECT.md"]).unwrap(),"first");
        fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rejected_push_survives_retry_and_divergence() {
        let dir = std::env::temp_dir().join(format!("orch-git-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        assert!(pending(&dir).is_err());
        git(&dir, &["init", "--bare", "remote.git"]).unwrap();
        git(&dir, &["clone", "remote.git", "a"]).unwrap();
        let a = dir.join("a");
        let b = dir.join("b");
        let file = "memory/procedures.jsonl";
        fs::create_dir(a.join("memory")).unwrap();
        fs::write(a.join(file), "initial").unwrap();
        git(&a, &["add", "."]).unwrap();
        git(&a, &["-c", "user.name=test", "-c", "user.email=test@localhost", "commit", "-m", "initial"]).unwrap();
        git(&a, &["push", "-u", "origin", "HEAD"]).unwrap();
        fs::write(a.join(file), "edited").unwrap();
        fs::write(a.join("PROFILE.md"), "new").unwrap();
        fs::rename(dir.join("remote.git"), dir.join("offline")).unwrap();
        assert!(push(&a, "test").is_err());
        assert!(git_changes(&a).unwrap().is_empty());
        assert!(!pending(&a).unwrap().is_empty());
        fs::rename(dir.join("offline"), dir.join("remote.git")).unwrap();
        push(&a, "test").unwrap();
        assert!(pending(&a).unwrap().is_empty());
        git(&dir, &["clone", "remote.git", "b"]).unwrap();
        assert_eq!(fs::read_to_string(b.join(file)).unwrap(), "edited");
        assert_eq!(fs::read_to_string(b.join("PROFILE.md")).unwrap(), "new");
        fs::write(b.join(file), "remote").unwrap();
        push(&b, "test").unwrap();
        fs::write(a.join(file), "local").unwrap();
        assert!(push(&a, "test").is_err());
        assert_eq!(fs::read_to_string(a.join(file)).unwrap(), "local");
        assert!(!pending(&a).unwrap().is_empty());
        fs::remove_file(b.join("PROFILE.md")).unwrap();
        push(&b, "test").unwrap();
        assert!(pending(&b).unwrap().is_empty());
        fs::remove_dir_all(dir).unwrap();
    }
}
