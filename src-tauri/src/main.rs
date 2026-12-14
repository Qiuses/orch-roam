#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
mod agent;
mod github;
mod guide;
mod key;
mod links;
mod store;
mod sync;
use github::Github;
use key::os;
use serde_json::{json, Value};
use std::{collections::BTreeSet, path::Path, process::Command, sync::Mutex};
use store::*;
type R<T> = Result<T, String>;
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
static DEVICE: Mutex<Option<String>> = Mutex::new(None);
static MUTATE: Mutex<()> = Mutex::new(());

fn open(target: &str, url: bool) -> R<()> {
    #[cfg(target_os = "macos")]
    let mut cmd = Command::new("/usr/bin/open");
    #[cfg(windows)]
    let mut cmd = if url {
        let mut c = Command::new("rundll32.exe");
        c.arg("url.dll,FileProtocolHandler");
        c
    } else {
        Command::new("explorer.exe")
    };
    let _ = url;
    cmd.arg(target).spawn().map_err(err)?;
    Ok(())
}
fn token(u: &User) -> R<String> {
    let s = os::get(u.id)?;
    if github::me(&s)?.id != u.id {
        return Err("凭据与当前账号不符".into());
    }
    Ok(s)
}
fn detail(dir: &Path) -> R<Value> {
    let b = baseline(dir)?;
    let l = scan(dir, &b.items, false)?;
    let diff = sync::delta(&l, &b.items);
    let removed = sync::removed(&b.items, &l);
    let deletes = removed.len();
    let signature = oid(&serde_json::to_vec(&removed).map_err(err)?);
    let cloud = load_or::<Revision>(&dir.join("remote.json"))?;
    Ok(
        json!({"dirty":diff.len(),"deleted":deletes,"signature":signature,"conflicts":sync::pending(dir)?,"head":b.head,"checked":b.checked,"remote":cloud.head,"recover":dir.join("transaction.json").exists(),"count":l.keys().filter(|k|!k.starts_with(META)).count()}),
    )
}
fn status(home: &Path) -> R<Value> {
    let Some(user) = load_or::<Login>(&home.join("login.json"))?.user else {
        return Ok(json!({"user":null}));
    };
    let cfg = settings(home, &user)?;
    let mut repos = vec![];
    for repo in &cfg.repos {
        let dir = repo_dir(home, &user, repo.id);
        let mut row = serde_json::to_value(repo).map_err(err)?;
        row["preset"] = json!(guide::is_preset(&repo.purpose));
        row["opened"] = json!(dir.join("opened.json").is_file());
        row["info"] = detail(&dir).unwrap_or_else(|e| json!({"error":e,"conflicts":[]}));
        repos.push(row)
    }
    let auth = os::get(user.id).is_ok();
    Ok(json!({"user":user,"auth":auth,"repos":repos,"settings":cfg}))
}
fn refresh(cfg: &Settings) -> Value {
    let mut warnings = vec![];
    for h in &cfg.hosts {
        if let Err(e) = links::host(h, true, cfg) {
            warnings.push(format!("{h} · {e}"))
        }
    }
    json!({"warning":warnings.join("\n")})
}
fn browse(dir: &Path, user: &User, repo: &Repo, data: &Value) -> R<Value> {
    let _g = lock(dir)?;
    let b = baseline(dir)?;
    let l = scan(dir, &b.items, false)?;
    let mut issue = None;
    let cloud = if data["refresh"] == true {
        match token(user).and_then(|t| sync::view_remote(dir, &Github { token: &t, repo })) {
            Ok(c) => c,
            Err(e) => {
                issue = Some(e);
                load_or(&dir.join("remote.json"))?
            }
        }
    } else {
        load_or(&dir.join("remote.json"))?
    };
    let mut rows = vec![];
    for k in l.keys().chain(cloud.items.keys()).collect::<BTreeSet<_>>() {
        if k.starts_with(META) {
            continue;
        }
        let (left, right, base) = (l.get(k), cloud.items.get(k), b.items.get(k));
        let state = if left == right {
            "equal"
        } else if base == right {
            "local"
        } else if base == left {
            "cloud"
        } else {
            "both"
        };
        rows.push(json!({"path":k,"local":left,"cloud":right,"state":state}))
    }
    Ok(json!({"rows":rows,"head":cloud.head,"checked":cloud.checked,"warning":issue}))
}
fn login(home: &Path, action: &str) -> R<Value> {
    let mut device = DEVICE.lock().map_err(err)?;
    if action == "cancel" {
        *device = None;
        return Ok(json!({}));
    }
    if action == "start" {
        let r = github::start()?;
        *device = Some(github::string(&r, "device_code")?.into());
        return Ok(
            json!({"code":github::string(&r,"user_code")?,"interval":r["interval"],"expires":r["expires_in"]}),
        );
    }
    let res = github::poll(device.as_deref().ok_or("登录已取消")?)?;
    if let Some(e) = res["error"].as_str() {
        return match e {
            "authorization_pending" | "slow_down" => Ok(json!({"waiting":e})),
            _ => Err("本次授权已取消或过期，请重试".into()),
        };
    }
    let secret = github::string(&res, "access_token")?;
    let user = github::me(secret)?;
    let _g = lock(home)?;
    if let Ok(prev) = active(home) {
        if prev.id != user.id {
            return Err("请用原账号授权，切换账号请先退出登录".into());
        }
    }
    os::put(user.id, secret)?;
    if os::get(user.id)? != secret {
        return Err("无法确认系统凭据，登录未完成".into());
    }
    save(
        &home.join("login.json"),
        &Login {
            user: Some(user.clone()),
        },
    )?;
    *device = None;
    let cfg = settings(home, &user)?;
    Ok(refresh(&cfg))
}
fn new_role(cfg: &Settings, v: &Value) -> R<bool> {
    let has_core = cfg.repos.iter().any(|r| r.core);
    let core = v["core"].as_bool().unwrap_or(!has_core);
    if core && has_core {
        return Err("已有核心身份。可以先作为项目加入，再到库设置中切换。".into());
    }
    Ok(core)
}
fn dispatch(home: &Path, a: &str, v: Value) -> R<Value> {
    let f = |k: &str| agent::field(&v, k);
    match a {
        "copy" => {
            arboard::Clipboard::new()
                .map_err(err)?
                .set_text(f("text")?)
                .map_err(err)?;
            return Ok(json!({}));
        }
        "authorize" => {
            open("https://github.com/login/device", true)?;
            return Ok(json!({}));
        }
        "status" => return status(home),
        "cancel" | "start" | "poll" => return login(home, a),
        _ => (),
    }
    let _serial = MUTATE.lock().map_err(err)?;
    let user = active(home)?;
    if v["user"].as_u64() != Some(user.id) {
        return Err("登录状态有变，请刷新".into());
    }
    let cfg = settings(home, &user)?;
    let id = v["id"].as_u64().unwrap_or(0);
    let d = repo_dir(home, &user, id);
    let on = v["on"] == true;
    let warn = || settings(home, &user).map(|s| refresh(&s));
    match a {
        "logout" => {
            let _g = lock(home)?;
            if active(home)? != user {
                return Err("当前账号已变化".into());
            }
            os::remove(user.id)?;
            save(&home.join("login.json"), &Login::default())?;
            let mut warnings = vec![];
            for h in &cfg.hosts {
                if let Err(e) = links::host(h, false, &cfg) {
                    warnings.push(e)
                }
            }
            if cfg.record.is_some() {
                if let Err(e) = links::hooks(false) {
                    warnings.push(e)
                }
            }
            let mut off = cfg;
            off.hosts.clear();
            off.record = None;
            off.auto = false;
            off.turns = false;
            save(&account(home, &user).join("settings.json"), &off)?;
            return Ok(json!({"warning":warnings.join("\n")}));
        }
        "list" => return serde_json::to_value(github::list(&token(&user)?)?).map_err(err),
        "mount" | "create" => {
            let core = new_role(&cfg, &v)?;
            if a == "create" {
                guide::name(f("name")?, core)?;
            }
            let t = token(&user)?;
            let mut repo = if a == "create" {
                github::create(&t, f("name")?, core)?
            } else {
                github::repo(&t, id)?
            };
            if cfg.repo(repo.id).is_ok() {
                return Err("该库已挂载".into());
            }
            repo.core = core;
            repo.purpose = guide::preset(core).to_owned();
            let dir = repo_dir(home, &user, repo.id);
            let server = Github {
                token: &t,
                repo: &repo,
            };
            let mut mounted = sync::run(&dir, &server, "pull");
            // GitHub may still be initializing the default branch. Never POST the creation twice.
            if a == "create" {
                for seconds in [1, 2, 4] {
                    if !matches!(&mounted,Err(e) if e.contains("409")||e.contains("未找到 GitHub"))
                    {
                        break;
                    }
                    std::thread::sleep(std::time::Duration::from_secs(seconds));
                    mounted = sync::run(&dir, &server, "pull");
                }
            }
            mounted
                .map_err(|e| format!("{} 已存在，挂载未完成。请从已有库重试。{e}", repo.name))?;
            let new_id = repo.id;
            update(home, &user, |s| {
                if s.repo(new_id).is_ok() {
                    return Err("该库已挂载".into());
                }
                new_role(s, &json!({"core":core}))?;
                s.repos.push(repo);
                Ok(())
            })?;
            let mut result = warn()?;
            result["id"] = json!(new_id);
            return Ok(result);
        }
        "config" => {
            update(home, &user, |s| {
                match f("key")? {
                    "auto" => s.auto = on,
                    "turns" => s.turns = on,
                    "onboarded" => s.onboarded = on,
                    _ => return Err("设置项不存在".into()),
                }
                Ok(())
            })?;
            return Ok(json!({}));
        }
        "host" => {
            let h = f("host")?;
            if !on && h == "codex" && cfg.record.is_some() {
                return Err("请先关闭本机事件记录".into());
            }
            links::host(h, on, &cfg)?;
            update(home, &user, |s| {
                s.hosts.retain(|x| x != h);
                if on {
                    s.hosts.push(h.into())
                }
                Ok(())
            })?;
            return Ok(json!({}));
        }
        "record" => {
            if on {
                cfg.repo(id)?;
                if !cfg.hosts.iter().any(|h| h == "codex") {
                    return Err("请先连接 Codex".into());
                }
            }
            links::hooks(on)?;
            update(home, &user, |s| {
                s.record = on.then_some(id);
                Ok(())
            })?;
            return Ok(json!({}));
        }
        _ => (),
    }
    let repo = cfg.repo(id)?;
    match a {
        "edit" => {
            let core = v["core"].as_bool().unwrap_or(repo.core);
            update(home, &user, |s| {
                guide::setup(s, id, core, v["purpose"].as_str().unwrap_or(""))
            })?;
            warn()
        }
        "unmount" => {
            let _g = lock(&d)?;
            if cfg.record == Some(id) {
                return Err("请先关闭此库的本机记录".into());
            }
            let info = detail(&d)?;
            if info["recover"] == true || info["dirty"] != 0 {
                return Err("该库还有未完成的更改，请先同步".into());
            }
            update(home, &user, |s| {
                s.repos.retain(|r| r.id != id);
                Ok(())
            })?;
            warn()
        }
        "folder" => {
            let p = files(&d);
            if !p.is_dir() || p.is_symlink() {
                return Err("副本目录不可用".into());
            }
            open(p.to_str().ok_or("路径无效")?, false)?;
            Ok(json!({}))
        }
        "sync" => {
            let t = token(&user)?;
            sync::run_checked(
                &d,
                &Github { token: &t, repo },
                f("mode")?,
                Some(v["deletions"].as_str().unwrap_or("")),
            )
        }
        "tree" => browse(&d, &user, repo, &v),
        "preview" => {
            let _g = lock(&d)?;
            let path = f("path")?;
            let local = sync::describe(read_live(&d, path, false)?);
            let c: Revision = load_or(&d.join("remote.json"))?;
            if c.head != f("head")? {
                return Err("云端目录已改变，请刷新".into());
            }
            let cloud = if let Some(entry) = c.items.get(path) {
                let b = if blob(&d, &entry.sha)?.exists() {
                    bytes(&d, entry)
                } else {
                    token(&user)
                        .and_then(|t| sync::download_file(&d, &Github { token: &t, repo }, entry))
                };
                match b {
                    Ok(b) => sync::describe(Some(b)),
                    Err(e) => json!({"error":e}),
                }
            } else {
                sync::describe(None)
            };
            Ok(json!({"local":local,"cloud":cloud}))
        }
        "conflict" => {
            let _g = lock(&d)?;
            sync::inspect(&d, f("key")?)
        }
        "resolve" => {
            let _g = lock(&d)?;
            if d.join("transaction.json").exists() {
                return Err("请先恢复上次同步".into());
            }
            sync::resolve(
                &d,
                f("key")?,
                f("version")?,
                f("choice")?,
                v["text"].as_str(),
            )
        }
        _ => Err("未知操作".into()),
    }
}
#[tauri::command]
async fn request(action: String, data: Value) -> R<Value> {
    tauri::async_runtime::spawn_blocking(move || dispatch(&root()?, &action, data))
        .await
        .map_err(err)?
}
fn main() {
    match std::env::args().nth(1).as_deref() {
        Some("--mcp") => {
            if let Ok(home) = root() {
                agent::serve(&home, std::env::args().nth(2))
            }
        }
        Some("--event") => {
            if let Ok(home) = root() {
                agent::hook(&home)
            }
        }
        _ => tauri::Builder::default()
            .invoke_handler(tauri::generate_handler![request])
            .run(tauri::generate_context!())
            .expect("OrchRoam Next"),
    }
}
