//! The desktop opens one short-lived inbox for one mounted repository. Neither
//! MCP nor optional local hook events can open, read, export or delete it.
use crate::{roam_ops, sessions, sync_guard};
use fs2::FileExt;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

const TTL: i64 = 12 * 60 * 60;
const MAX: usize = 7_900_000;
const INBOX: &str = ".orch-chat-inbox";
const NO_INBOX: &str = "未开启聊天接收，请在 OrchRoam 工作台为目标仓库生成接收指令。";

#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
#[serde(rename_all = "lowercase")]
enum Role {
    User,
    Assistant,
}
#[derive(Serialize, Deserialize, PartialEq, Eq, Clone)]
#[serde(deny_unknown_fields)]
struct Message {
    role: Role,
    text: String,
}

#[derive(Serialize, Deserialize)]
struct Draft {
    code: String,
    slug: String,
    repo: String,
    account: String,
    expires: i64,
    updated: i64,
    messages: Vec<Message>,
    #[serde(default)]
    session: Option<String>,
    #[serde(default)]
    last_turn: Option<String>,
    #[serde(default)]
    pending_turn: Option<String>,
    #[serde(default)]
    stopped: bool,
}
fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
fn random_code() -> Result<String, String> {
    let mut b = [0u8; 12];
    SystemRandom::new()
        .fill(&mut b)
        .map_err(|_| "无法生成接收码")?;
    Ok(b.iter().map(|v| format!("{v:02x}")).collect())
}
fn ioerr(e: std::io::Error) -> String {
    format!("本机对话草稿读写失败：{e}")
}
fn locked<T>(
    root: &Path,
    create: bool,
    action: impl FnOnce(&Path) -> Result<T, String>,
) -> Result<T, String> {
    let folder = root.join(INBOX);
    if root.is_symlink() || !root.is_dir() || folder.is_symlink() {
        return Err(NO_INBOX.into());
    }
    if create && !folder.exists() {
        let mut b = fs::DirBuilder::new();
        #[cfg(unix)]
        {
            use std::os::unix::fs::DirBuilderExt;
            b.mode(0o700);
        }
        b.create(&folder).map_err(ioerr)?;
    }
    if !folder.is_dir() {
        return Err(NO_INBOX.into());
    }
    let lock = folder.join("lock");
    let path = folder.join("draft.json");
    if lock.is_symlink() || path.is_symlink() {
        return Err("草稿目录异常".into());
    }
    let gate = fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(false)
        .open(lock)
        .map_err(ioerr)?;
    gate.lock_exclusive().map_err(ioerr)?;
    action(&path)
}
fn load(p: &Path) -> Result<Draft, String> {
    if !p.try_exists().map_err(ioerr)? {
        return Err(NO_INBOX.into());
    }
    serde_json::from_slice(&fs::read(p).map_err(ioerr)?)
        .map_err(|_| "无法读取对话草稿，已保留原文件。".into())
}
fn save(p: &Path, d: &Draft) -> Result<(), String> {
    let temp = p.with_extension(random_code()?);
    let mut opts = fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&temp).map_err(ioerr)?;
    let result = (|| {
        serde_json::to_writer(&mut file, d).map_err(|e| e.to_string())?;
        file.flush().map_err(ioerr)?;
        file.sync_all().map_err(ioerr)?;
        drop(file);
        fs::rename(&temp, p).map_err(ioerr)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}
fn target(root: &Path, slug: &str) -> Result<roam_ops::CapsuleRecord, String> {
    let cap = roam_ops::read_capsules_registry(&root.join("capsules.json"))
        .and_then(|r| r.capsules.into_iter().find(|c| c.slug == slug))
        .ok_or("目标仓库已卸载，请检查挂载状态。")?;
    let p = Path::new(&cap.dir);
    if p.parent() != Some(root) || p.is_symlink() || !p.is_dir() {
        return Err("工作副本不可用。".into());
    }
    Ok(cap)
}
impl Draft {
    fn bound(&self, root: &Path) -> Result<PathBuf, String> {
        let c = target(root, &self.slug)?;
        if c.repo_name != self.repo || c.account_id != self.account {
            return Err("仓库或账号已变更，已停止接收。".into());
        }
        Ok(PathBuf::from(c.dir))
    }
    fn active(&self) -> bool {
        !self.stopped && now() < self.expires
    }
    fn body(&self) -> String {
        let mut body =
            String::from("# 聊天记录\n\n> 仅含本次接收到的对话文字，可能缺少早期消息和附件。\n");
        for m in &self.messages {
            body.push_str(if m.role == Role::User {
                "\n## 用户\n\n"
            } else {
                "\n## 助手\n\n"
            });
            body.push_str(&m.text);
            body.push('\n');
        }
        body
    }
    fn info(&self, preview: bool) -> Value {
        let users = self
            .messages
            .iter()
            .filter(|m| m.role == Role::User)
            .count();
        let mut result = json!({"slug":self.slug,"repo":self.repo,"code":self.code,"count":self.messages.len(),
            "users":users,"assistants":self.messages.len()-users,"updated":self.updated,
            "active":self.active(),"expires":self.expires,"localHook":self.session.is_some()});
        if preview {
            result["body"] = Value::String(self.body());
        }
        result
    }
    fn append(&mut self, offset: usize, messages: Vec<Message>) -> Result<(), String> {
        if !self.active() {
            return Err("接收已结束，原草稿保留在本机。".into());
        }
        if messages.is_empty()
            || messages.len() > 512
            || messages
                .iter()
                .any(|m| m.text.trim().is_empty() || m.text.contains(&self.code))
        {
            return Err("仅接收非空、可见的用户与助手正文。请移除接收指令和接收码。".into());
        }
        let len = self.messages.len();
        if offset < len
            && self
                .messages
                .get(offset..offset.saturating_add(messages.len()))
                == Some(messages.as_slice())
        {
            return Ok(());
        }
        if offset != len {
            return Err(format!(
                "消息位置不符，当前 offset 为 {len}，请核对后仅补交缺少的消息。"
            ));
        }
        self.messages.extend(messages);
        if self.messages.len() > 20000 || self.body().len() > MAX {
            return Err("本次接收已达上限，请先归档。".into());
        }
        self.updated = now();
        Ok(())
    }
}
fn edit(
    root: &Path,
    op: &str,
    slug: &str,
    code: &str,
    count: usize,
    content: Option<&str>,
) -> Result<Value, String> {
    if op == "status"
        && !root
            .join(INBOX)
            .join("draft.json")
            .try_exists()
            .map_err(ioerr)?
    {
        return Ok(Value::Null);
    }
    locked(root, op == "begin", |p| {
        if op == "begin" {
            if p.try_exists().map_err(ioerr)? {
                return Err("请先查看已有草稿，或结束上一次接收。".into());
            }
            let c = target(root, slug)?;
            let d = Draft {
                code: random_code()?,
                slug: c.slug,
                repo: c.repo_name,
                account: c.account_id,
                expires: now() + TTL,
                updated: 0,
                messages: Vec::new(),
                session: None,
                last_turn: None,
                pending_turn: None,
                stopped: false,
            };
            save(p, &d)?;
            return Ok(d.info(false));
        }
        let mut d = load(p)?;
        if op == "status" {
            return Ok(d.info(false));
        }
        if d.code != code || d.slug != slug || d.messages.len() != count {
            return Err("对话有更新，请刷新并重新预览。".into());
        }
        match op {
            "preview" => Ok(d.info(true)),
            "stop" => {
                d.stopped = true;
                save(p, &d)?;
                Ok(d.info(false))
            }
            "discard" => {
                fs::remove_file(p).map_err(ioerr)?;
                Ok(Value::Null)
            }
            "archive" => {
                if d.active() {
                    return Err("请先停止接收并核对草稿。".into());
                }
                if count == 0 {
                    return Err("未收到消息，不能归档。".into());
                }
                let dir = d.bound(root)?;
                let body = content.ok_or("缺少已核对的正文")?;
                let rel = sessions::import_dialogue(&dir, body)?;
                fs::remove_file(p).map_err(ioerr)?;
                Ok(Value::String(rel))
            }
            _ => Err("未知接收操作".into()),
        }
    })
}

#[tauri::command]
pub async fn chat_inbox(
    op: String,
    slug: Option<String>,
    code: Option<String>,
    count: Option<usize>,
    content: Option<String>,
) -> Result<Value, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = crate::device_login::lock()?;
        edit(
            &roam_ops::default_guest_dir(),
            &op,
            &slug.unwrap_or_default(),
            &code.unwrap_or_default(),
            count.unwrap_or_default(),
            content.as_deref(),
        )
    })
    .await
    .map_err(|e| e.to_string())?
}

pub fn receive(dir: &Path, slug: &str, args: &Value) -> Result<String, String> {
    let root = dir.parent().ok_or(NO_INBOX)?;
    locked(root, false, |p| {
        let mut d = load(p)?;
        if d.slug != slug
            || args["code"].as_str() != Some(&d.code)
            || args["capsule"].as_str() != Some(&d.repo)
            || d.bound(root)? != dir
        {
            return Err("接收码或目标仓库不匹配。".into());
        }
        let offset = args["offset"]
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .ok_or("缺少消息位置")?;
        let messages: Vec<Message> = serde_json::from_value(args["messages"].clone())
            .map_err(|_| "仅支持 user 和 assistant 的文字消息。")?;
        if d.session.is_some() && d.pending_turn.is_some() {
            return Err("本轮由本机事件接收，请勿再次发送。".into());
        }
        d.append(offset, messages)?;
        save(p, &d)?;
        let next = d.messages.len();
        let more = if d.session.is_some() {
            "后续由本机事件记录，无需再次提交。"
        } else {
            "后续按用户授权只追加新消息，若无法继续请说明。"
        };
        Ok(format!(
            "本机草稿共 {next} 条，下一批 offset={next}。{more} 尚未入库、未上传。"
        ))
    })
}

// Called before detaching even when there are no Git changes.
pub fn before_detach(root: &Path, slug: Option<&str>) -> Result<(), String> {
    if !root
        .join(INBOX)
        .join("draft.json")
        .try_exists()
        .map_err(ioerr)?
    {
        return Ok(());
    }
    locked(root, false, |p| {
        let d = load(p)?;
        if slug.is_some_and(|s| s != d.slug) {
            return Ok(());
        }
        if !d.messages.is_empty() {
            return Err(format!(
                "{} 还有 {} 条未归档的聊天消息。请先在工作台预览归档或明确丢弃。",
                d.repo,
                d.messages.len()
            ));
        }
        fs::remove_file(p).map_err(ioerr)
    })
}

// Local-only Work/Codex can provide the exact submitted prompt and final
// message, even without a transcript file. Never follow transcript_path.
fn event(root: &Path, v: &Value) -> Result<(), String> {
    if !root.join(INBOX).join("draft.json").is_file() || v["agent_id"].is_string() {
        return Ok(());
    }
    let (Some(id), Some(turn), Some(kind)) = (
        v["session_id"].as_str(),
        v["turn_id"].as_str(),
        v["hook_event_name"].as_str(),
    ) else {
        return Ok(());
    };
    if id.is_empty() || turn.is_empty() || !matches!(kind, "UserPromptSubmit" | "Stop") {
        return Ok(());
    }
    locked(root, false, |p| {
        let mut d = load(p)?;
        if !d.active() {
            return Ok(());
        }
        let sid = sync_guard::digest(id.as_bytes());
        let tid = sync_guard::digest(turn.as_bytes());
        let prompt = v["prompt"].as_str().unwrap_or_default();
        if d.session.is_none() {
            if kind != "UserPromptSubmit"
                || prompt.lines().next() != Some(&format!("OrchRoam 接收 {}", d.code))
                || !d.messages.is_empty()
            {
                return Ok(());
            }
            d.session = Some(sid);
        } else if d.session.as_deref() != Some(&sid) {
            return Ok(());
        } else if kind == "UserPromptSubmit" {
            if prompt.trim() == "OrchRoam 停止接收" {
                d.stopped = true;
            } else if d.last_turn.as_ref() == Some(&tid)
                || prompt.trim().is_empty()
                || prompt.contains(&d.code)
            {
                return Ok(());
            } else {
                d.append(
                    d.messages.len(),
                    vec![Message {
                        role: Role::User,
                        text: prompt.into(),
                    }],
                )?;
                d.last_turn = Some(tid.clone());
                d.pending_turn = Some(tid);
            }
        } else {
            if d.pending_turn.as_ref() != Some(&tid) {
                return Ok(());
            }
            if let Some(text) = v["last_assistant_message"]
                .as_str()
                .filter(|s| !s.trim().is_empty())
            {
                d.append(
                    d.messages.len(),
                    vec![Message {
                        role: Role::Assistant,
                        text: text.into(),
                    }],
                )?;
            }
            d.pending_turn = None;
        }
        d.bound(root)?;
        save(p, &d)
    })
}
pub fn handle_event() {
    let mut input = Vec::new();
    let result = (|| {
        std::io::stdin()
            .take(16_000_001)
            .read_to_end(&mut input)
            .map_err(ioerr)?;
        let v: Value = serde_json::from_slice(&input).map_err(|_| "无效事件")?;
        event(&roam_ops::default_guest_dir(), &v)
    })();
    // Errors are visible, never block the user's turn or echo its content.
    if result.is_err() {
        println!(
            "{}",
            json!({"systemMessage":"OrchRoam 未确认本轮接收，请检查草稿。"})
        );
    } else {
        println!("{{}}");
    }
}

// Give the user a snippet for manual review. Never edit trust settings.
#[tauri::command]
pub fn chat_hook_example() -> Result<String, String> {
    let bin = std::env::current_exe().map_err(ioerr)?;
    let path = bin.to_str().ok_or("无法读取程序路径")?;
    if path.contains(['\n', '\r', '\'', '"', '`', '$', '%', '!']) {
        return Err("请先将应用安装到标准位置。".into());
    }
    let cmd = if cfg!(windows) {
        format!("\"{path}\" --orch-chat-event")
    } else {
        format!("'{path}' --orch-chat-event")
    };
    let entry = json!([{"hooks":[{"type":"command","command":cmd,"timeout":5}]}]);
    serde_json::to_string_pretty(&json!({"hooks":{"UserPromptSubmit":entry,"Stop":entry}}))
        .map_err(|e| e.to_string())
}

// Verify the specific content-addressed document in the confirmed revision.
// A clean working copy or a successful push alone does not prove it is present.
pub fn validate_path(rel: &str) -> Result<(), String> {
    let key = rel
        .strip_prefix("conversations/chatgpt/")
        .and_then(|v| v.strip_suffix(".md"))
        .ok_or("对话路径无效")?;
    if key.len() != 24
        || !key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
    {
        return Err("对话编号无效".into());
    }
    Ok(())
}
pub fn verify_archive(dir: &Path, rel: &str, rev: &str, token: &str) -> Result<(), String> {
    validate_path(rel)?;
    if !matches!(rev.len(), 40 | 64) || !rev.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err("提交号无效".into());
    }
    let expected = fs::read(dir.join(rel)).map_err(ioerr)?;
    if crate::sessions::dialogue_path(&expected) != rel {
        return Err("归档正文与预览版本不一致。".into());
    }
    let actual = if dir.join(".git").is_dir() {
        let out = std::process::Command::new("git")
            .current_dir(dir)
            .args(["cat-file", "blob", &format!("{rev}:{rel}")])
            .output()
            .map_err(ioerr)?;
        if !out.status.success() {
            return Err("远端对应提交内没有对话文件，请检查 Git 忽略规则。".into());
        }
        out.stdout
    } else {
        crate::github_api::dialogue_at(dir, rel, rev, token)?
    };
    let normalized = |t: &[u8]| {
        String::from_utf8(t.to_owned())
            .map(|s| s.replace("\r\n", "\n"))
            .map_err(|_| "对话不是有效文本")
    };
    if expected != actual && normalized(&expected)? != normalized(&actual)? {
        return Err("远端对话与预览版本内容不符。".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    struct Fixture(PathBuf, String);
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }
    fn fixture() -> Fixture {
        let root = std::env::temp_dir().join(random_code().unwrap());
        let dir = root.join("work");
        fs::create_dir_all(&dir).unwrap();
        let reg = json!({"default_slug":"work","capsules":[{"repo_name":"sample/work","slug":"work","repo_url":"test","skill":"orch-work","dir":dir,"account_id":"fixture"}]});
        fs::write(root.join("capsules.json"), reg.to_string()).unwrap();
        let v = edit(&root, "begin", "work", "", 0, None).unwrap();
        Fixture(root, v["code"].as_str().unwrap().into())
    }
    #[test]
    fn staged_only_ordered_retries_and_detach_guard() {
        let f = fixture();
        let dir = f.0.join("work");
        let mut args = json!({"capsule":"sample/work","code":f.1,"offset":0,"messages":[{"role":"user","text":"hello"},{"role":"assistant","text":"world"}]});
        let send = |a: &Value| receive(&dir, "work", a);
        let edit_at =
            |op: &str, count: usize, body: Option<&str>| edit(&f.0, op, "work", &f.1, count, body);
        let mut bad = args.clone();
        bad["capsule"] = json!("sample/core");
        assert!(send(&bad).is_err());
        bad = args.clone();
        bad["code"] = json!("wrong");
        assert!(send(&bad).is_err());
        bad = args.clone();
        bad["messages"][1]["role"] = json!("system");
        assert!(send(&bad).is_err());
        assert!(send(&args).unwrap().contains("offset=2"));
        assert!(send(&args).unwrap().contains("offset=2"));
        args["offset"] = json!(3);
        assert!(send(&args).is_err());
        args["offset"] = json!(2);
        args["messages"] = json!([{"role":"user","text":"additional"}]);
        assert!(send(&args).unwrap().contains("offset=3"));
        assert!(before_detach(&f.0, Some("core")).is_ok());
        assert!(before_detach(&f.0, None).is_err());
        assert!(edit_at("discard", 2, None).is_err());
        assert!(edit_at("archive", 2, Some("old preview")).is_err());
        assert!(!dir.join("conversations").exists());
        let status = edit_at("stop", 3, None).unwrap();
        assert!(status.get("body").is_none());
        assert!(send(&args).is_err());
        let preview = edit_at("preview", 3, None).unwrap();
        let body = preview["body"].as_str().unwrap();
        assert!(body.contains("hello") && body.contains("additional"));
        let redacted = body.replace("additional", "edited");
        let rel = edit_at("archive", 3, Some(&redacted)).unwrap();
        assert_eq!(
            fs::read_to_string(dir.join(rel.as_str().unwrap())).unwrap(),
            redacted
        );
        assert!(before_detach(&f.0, None).is_ok());
        assert!(send(&args).is_err());
    }
    #[test]
    fn native_events_without_transcript_only_include_paired_turns() {
        let f = fixture();
        let submit = |id: &str, turn: &str, content: &str| {
            event(&f.0,&json!({"session_id":id,"turn_id":turn,"hook_event_name":"UserPromptSubmit","prompt":content,"transcript_path":null})).unwrap()
        };
        let stop = |id: &str, turn: &str, content: &str| {
            event(&f.0,&json!({"session_id":id,"turn_id":turn,"hook_event_name":"Stop","last_assistant_message":content,"transcript_path":null})).unwrap()
        };
        submit("a", "0", "not recorded");
        submit("a", "1", &format!("OrchRoam 接收 {}\nrequest", f.1));
        stop("a", "1", "not recorded");
        submit("b", "2", "not recorded");
        submit("a", "2", "my question");
        submit("a", "2", "my question");
        stop("b", "2", "not recorded");
        stop("a", "3", "not recorded");
        stop("a", "2", "my answer");
        stop("a", "2", "not recorded");
        submit("a", "2", "my question");
        submit("a", "3", "OrchRoam 停止接收");
        submit("a", "4", "not recorded");
        let preview = edit(&f.0, "preview", "work", &f.1, 2, None).unwrap();
        let body = preview["body"].as_str().unwrap();
        assert!(!body.contains("not recorded") && !body.contains(&f.1));
        assert!(body.contains("my question") && body.contains("my answer"));
        assert_eq!(preview["active"], false);
    }
    #[test]
    fn time_limit_stops_receipt_but_preserves_the_draft() {
        let f = fixture();
        let path = f.0.join(INBOX).join("draft.json");
        let mut d = load(&path).unwrap();
        d.append(
            0,
            vec![Message {
                role: Role::User,
                text: "keep me".into(),
            }],
        )
        .unwrap();
        d.expires = now() - 1;
        save(&path, &d).unwrap();
        let args = json!({"capsule":"sample/work","code":f.1,"offset":1,"messages":[{"role":"assistant","text":"late"}]});
        assert!(receive(&f.0.join("work"), "work", &args).is_err());
        assert!(
            edit(&f.0, "preview", "work", &f.1, 1, None).unwrap()["body"]
                .as_str()
                .unwrap()
                .contains("keep me")
        );
        assert!(edit(&f.0, "begin", "work", "", 0, None).is_err());
    }
}
