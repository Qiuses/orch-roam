//! Shared scope and fail-closed change detection for disposable worktrees.
use std::{collections::BTreeMap, fs, path::Path, process::Command};

const ROOTS: &[&str] = &[
    "capsule.json", "orchestration.json", ".orch-index.json", "PROFILE.md",
    "PROJECT.md", "ROADMAP.md", "STYLE_GUIDE.md", "TOPICS.md", "SOURCES.md",
    "SYNTHESIS.md", "memory", "evolution", "extensions", "sessions",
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
    let mut files = git_changes(root)?;
    // A rejected push leaves a clean worktree with an unpushed commit.
    if git(root, &["rev-parse", "HEAD"])? != git(root, &["rev-parse", "@{upstream}"])? {
        files.push("待确认的 Git 提交".into());
    }
    Ok(files)
}

pub fn push(root: &Path, token: &str) -> Result<(), String> {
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
    let send = || crate::roam_ops::run_git_with_token(
        &["push", "--porcelain", "origin", "HEAD"], token, Some(root));
    let mut result = send()?;
    // Do not retry authentication errors, policy failures or transport failures.
    if !result.status.success() && String::from_utf8_lossy(&result.stdout)
        .lines().any(|line| line.starts_with("!\t") && line.contains("[rejected]")) {
        crate::git_merge::reconcile(root, token)
            .map_err(|e| format!("自动合并已停止，保留本地提交：{e}"))?;
        result = send()?;
    }
    if !result.status.success() {
        return Err(format!("推送失败，已保留本地提交，请检查网络或远端分歧：{}",
            String::from_utf8_lossy(&result.stderr)));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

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
