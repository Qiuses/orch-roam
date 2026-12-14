use crate::{err, R};
use serde::{de::DeserializeOwned, Deserialize, Serialize};
use std::{
    collections::BTreeMap,
    fs,
    io::Write,
    path::{Path, PathBuf},
};

pub const LIMIT: u64 = 12 * 1024 * 1024;
pub const META: &str = ".orchroam/conflicts/";
pub fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
pub fn oid(bytes: &[u8]) -> String {
    use ring::digest::{Context, SHA1_FOR_LEGACY_USE_ONLY};
    let mut ctx = Context::new(&SHA1_FOR_LEGACY_USE_ONLY);
    ctx.update(format!("blob {}\0", bytes.len()).as_bytes());
    ctx.update(bytes);
    ctx.finish()
        .as_ref()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}
pub fn valid_hash(v: &str) -> bool {
    v.len() == 40 && v.bytes().all(|b| b.is_ascii_hexdigit())
}
pub fn root() -> R<PathBuf> {
    Ok(dirs::data_local_dir()
        .ok_or("无法定位用户数据目录")?
        .join("io.qiuses.orchroam.next"))
}
pub fn mkdir(p: &Path) -> R<()> {
    let mut d = fs::DirBuilder::new();
    d.recursive(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::DirBuilderExt;
        d.mode(0o700);
    }
    d.create(p).map_err(err)
}
pub fn lock(p: &Path) -> R<fs::File> {
    mkdir(p)?;
    let f = fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(p.join("guard"))
        .map_err(err)?;
    fs2::FileExt::lock_exclusive(&f).map_err(err)?;
    Ok(f)
}
pub fn write(p: &Path, bytes: &[u8]) -> R<()> {
    let parent = p.parent().ok_or("目标路径无效")?;
    mkdir(parent)?;
    let mut f = tempfile::Builder::new()
        .prefix(".orchroam-write-")
        .tempfile_in(parent)
        .map_err(err)?;
    f.write_all(bytes).map_err(err)?;
    f.as_file().sync_all().map_err(err)?;
    f.persist(p).map_err(err)?;
    Ok(())
}
pub fn save(p: &Path, v: &impl Serialize) -> R<()> {
    write(p, &serde_json::to_vec(v).map_err(err)?)
}
pub fn load<T: DeserializeOwned>(p: &Path) -> R<T> {
    serde_json::from_slice(&fs::read(p).map_err(err)?)
        .map_err(|_| format!("无法读取 {}，已保留原文件", p.display()))
}
pub fn load_or<T: Default + DeserializeOwned>(p: &Path) -> R<T> {
    if !p.try_exists().map_err(err)? {
        Ok(T::default())
    } else {
        load(p)
    }
}

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
pub struct User {
    pub id: u64,
    pub login: String,
}
#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Repo {
    pub id: u64,
    pub name: String,
    #[serde(default)]
    pub display: String,
    pub branch: String,
    pub purpose: String,
    pub core: bool,
}
#[derive(Serialize, Deserialize, Clone, Default)]
#[serde(default)]
pub struct Settings {
    pub repos: Vec<Repo>,
    pub auto: bool,
    pub hosts: Vec<String>,
    pub record: Option<u64>,
    pub turns: bool,
    pub onboarded: bool,
}
#[derive(Serialize, Deserialize, Default)]
pub struct Login {
    pub user: Option<User>,
}
impl Settings {
    pub fn repo(&self, id: u64) -> R<&Repo> {
        self.repos
            .iter()
            .find(|r| r.id == id)
            .ok_or_else(|| "请先挂载目标库".into())
    }
}
pub fn account(home: &Path, user: &User) -> PathBuf {
    home.join("accounts").join(user.id.to_string())
}
pub fn active(home: &Path) -> R<User> {
    load_or::<Login>(&home.join("login.json"))?
        .user
        .ok_or_else(|| "请在 OrchRoam Next 登录".into())
}
pub fn settings(home: &Path, user: &User) -> R<Settings> {
    let mut s: Settings = load_or(&account(home, user).join("settings.json"))?;
    for r in &mut s.repos {
        if crate::guide::is_preset(&r.purpose) {
            r.purpose = crate::guide::preset(r.core).to_owned()
        }
    }
    Ok(s)
}
pub fn update(home: &Path, user: &User, fnc: impl FnOnce(&mut Settings) -> R<()>) -> R<()> {
    let _guard = lock(home)?;
    if active(home)?.id != user.id {
        return Err("登录账号已改变".into());
    }
    let mut s = settings(home, user)?;
    fnc(&mut s)?;
    save(&account(home, user).join("settings.json"), &s)
}
pub fn repo_dir(home: &Path, user: &User, id: u64) -> PathBuf {
    account(home, user).join("libraries").join(id.to_string())
}
pub fn files(dir: &Path) -> PathBuf {
    dir.join("files")
}
#[derive(Clone, Serialize, Deserialize, Debug, PartialEq, Eq)]
pub struct Entry {
    pub sha: String,
    pub mode: String,
    pub size: u64,
}
pub type Tree = BTreeMap<String, Entry>;
#[derive(Clone, Serialize, Deserialize, Default, Debug, PartialEq)]
#[serde(default)]
pub struct Revision {
    pub head: String,
    pub tree: String,
    pub items: Tree,
    pub checked: i64,
}
pub fn baseline(dir: &Path) -> R<Revision> {
    load_or(&dir.join("base.json"))
}
pub fn blob(dir: &Path, id: &str) -> R<PathBuf> {
    if !valid_hash(id) {
        return Err("对象编号无效".into());
    }
    Ok(dir.join("objects").join(id))
}
pub fn remember(dir: &Path, bytes: &[u8]) -> R<Entry> {
    let sha = oid(bytes);
    let p = blob(dir, &sha)?;
    if !p.exists() {
        write(&p, bytes)?;
    }
    Ok(Entry {
        sha,
        mode: "100644".into(),
        size: bytes.len() as u64,
    })
}
pub fn bytes(dir: &Path, e: &Entry) -> R<Vec<u8>> {
    let data = fs::read(blob(dir, &e.sha)?).map_err(err)?;
    if oid(&data) != e.sha {
        return Err("本机缓存校验未通过，已中止写入".into());
    }
    Ok(data)
}
pub fn excluded(part: &str) -> bool {
    let lower = part.to_ascii_lowercase();
    let p = lower.as_str();
    matches!(
        p,
        ".git"
            | ".ssh"
            | ".aws"
            | ".gnupg"
            | ".ds_store"
            | "thumbs.db"
            | ".npmrc"
            | ".netrc"
            | "id_rsa"
            | "id_ed25519"
            | "node_modules"
            | ".venv"
            | ".env"
            | "credentials.json"
    ) || p.starts_with(".env.")
        || p.starts_with(".orchroam-write-")
        || [".pem", ".p12", ".pfx", ".key"]
            .iter()
            .any(|s| p.ends_with(s))
}
pub fn allowed(rel: &str, system: bool) -> R<()> {
    if rel.len() > 2048 || rel.split('/').count() > 80 {
        return Err("路径过长".into());
    }
    for part in rel.split('/') {
        if part.is_empty()
            || part == "."
            || part == ".."
            || part
                .chars()
                .any(|c| c.is_control() || r#"\:*?"<>|"#.contains(c))
            || part.ends_with([' ', '.'])
            || excluded(part)
            || (part.eq_ignore_ascii_case(".orchroam") && (!system || !rel.starts_with(META)))
        {
            return Err(format!("不支持或受保护的路径 {rel}"));
        }
    }
    if rel.starts_with(META)
        && !valid_hash(
            rel.trim_start_matches(META)
                .strip_suffix(".json")
                .unwrap_or(""),
        )
    {
        return Err("无效的分歧记录".into());
    }
    Ok(())
}
pub fn safe(dir: &Path, rel: &str, system: bool) -> R<PathBuf> {
    allowed(rel, system)?;
    let mut path = files(dir);
    if path.is_symlink() {
        return Err("工作区不能是符号链接".into());
    }
    for part in rel.split('/') {
        path.push(part);
        if path.is_symlink() {
            return Err("拒绝读写符号链接".into());
        }
    }
    Ok(path)
}
pub fn read_live(dir: &Path, rel: &str, system: bool) -> R<Option<Vec<u8>>> {
    let p = safe(dir, rel, system)?;
    match fs::metadata(&p) {
        Ok(m)
            if m.is_file()
                && m.len()
                    <= if rel.starts_with(META) {
                        5 * LIMIT
                    } else {
                        LIMIT
                    } =>
        {
            Ok(Some(fs::read(p).map_err(err)?))
        }
        Ok(_) => Err(format!("{rel} 不是普通文件或超出 12 MiB 限制")),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(err(e)),
    }
}
pub fn paths(dir: &Path) -> R<Vec<String>> {
    fn visit(root: &Path, path: &Path, rows: &mut Vec<String>) -> R<()> {
        if path.is_symlink() {
            return Err("无法处理符号链接".into());
        }
        for item in fs::read_dir(path).map_err(err)? {
            let entry = item.map_err(err)?;
            let p = entry.path();
            if excluded(entry.file_name().to_str().ok_or("文件名编码无效")?) {
                continue;
            }
            let rel = p
                .strip_prefix(root)
                .map_err(err)?
                .to_str()
                .ok_or("非 UTF-8 文件名")?
                .replace(std::path::MAIN_SEPARATOR, "/");
            let kind = entry.file_type().map_err(err)?;
            if kind.is_dir() {
                if rel != ".orchroam" && rel != ".orchroam/conflicts" {
                    allowed(&rel, false)?;
                }
                visit(root, &p, rows)?
            } else if kind.is_file() {
                allowed(&rel, true)?;
                rows.push(rel);
            } else {
                return Err(format!("不支持链接或特殊文件 {rel}"));
            }
        }
        Ok(())
    }
    let mut rows = Vec::new();
    visit(&files(dir), &files(dir), &mut rows)?;
    rows.sort();
    Ok(rows)
}
pub fn scan(dir: &Path, base: &Tree, cache: bool) -> R<Tree> {
    let mut result = Tree::new();
    for path in paths(dir)? {
        let b = read_live(dir, &path, true)?.ok_or("扫描时文件已移动，请重试")?;
        let mut e = if cache {
            remember(dir, &b)?
        } else {
            Entry {
                sha: oid(&b),
                mode: "100644".into(),
                size: b.len() as u64,
            }
        };
        if let Some(prev) = base.get(&path) {
            e.mode = prev.mode.clone()
        }
        result.insert(path, e);
    }
    Ok(result)
}
pub fn check_names(map: &Tree) -> R<()> {
    let mut seen = std::collections::HashMap::new();
    for k in map.keys() {
        allowed(k, true)?;
        let mut prefix = String::new();
        let mut parts = k.split('/').peekable();
        while let Some(part) = parts.next() {
            if !prefix.is_empty() {
                prefix.push('/')
            }
            prefix.push_str(part);
            let v = (&prefix[..], parts.peek().is_none());
            let prior = seen
                .entry(prefix.to_lowercase())
                .or_insert_with(|| (prefix.clone(), v.1));
            if (prior.0.as_str(), prior.1) != v {
                return Err(format!("同名文件或目录冲突 {k}，已保留原件"));
            }
        }
    }
    Ok(())
}
