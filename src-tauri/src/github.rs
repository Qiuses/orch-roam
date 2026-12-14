use crate::{
    err,
    store::*,
    sync::{delta, Remote},
    R,
};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde_json::{json, Value};
use std::{io::Read, path::Path, time::Duration};
const CLIENT: &str = "Ov23lipdus1D65SCGdHw";
fn http(method: &str, url: &str, token: &str) -> ureq::Request {
    let agent = ureq::AgentBuilder::new()
        .timeout(Duration::from_secs(75))
        .redirects(0)
        .build();
    let mut q = agent
        .request(method, url)
        .set("User-Agent", "OrchRoam-Next/6")
        .set("Accept", "application/json");
    if !token.is_empty() {
        q = q.set("Authorization", &format!("Bearer {token}"))
    }
    q
}
fn response(res: Result<ureq::Response, ureq::Error>) -> R<Value> {
    let r = res.map_err(|e| match e {
        ureq::Error::Status(401, _) => "GitHub 授权已失效，请重新登录".to_string(),
        ureq::Error::Status(403, _) => "GitHub 拒绝操作，请检查权限、分支规则或请求额度".into(),
        ureq::Error::Status(404, _) => "未找到 GitHub 仓库或分支，请检查账号权限".into(),
        ureq::Error::Status(n, _) => format!("GitHub 返回 HTTP {n}，请核对云端状态"),
        ureq::Error::Transport(_) => "无法连接 GitHub，保留本地文件，请稍后重试".to_string(),
    })?;
    if !(200..300).contains(&r.status()) {
        return Err("GitHub 地址发生变化，请重新连接".into());
    }
    serde_json::from_reader(r.into_reader().take(70 * 1024 * 1024))
        .map_err(|_| "GitHub 数据不完整".into())
}
pub fn start() -> R<Value> {
    response(
        http("POST", "https://github.com/login/device/code", "")
            .send_form(&[("client_id", CLIENT), ("scope", "repo")]),
    )
}
pub fn poll(code: &str) -> R<Value> {
    response(
        http("POST", "https://github.com/login/oauth/access_token", "").send_form(&[
            ("client_id", CLIENT),
            ("device_code", code),
            ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ]),
    )
}
fn api(token: &str, method: &str, path: &str, body: Value) -> R<Value> {
    let q = http(method, &format!("https://api.github.com/{path}"), token);
    response(if method == "GET" {
        q.call()
    } else {
        q.send_json(body)
    })
}
fn get(token: &str, path: &str) -> R<Value> {
    api(token, "GET", path, Value::Null)
}
pub fn me(t: &str) -> R<User> {
    serde_json::from_value(get(t, "user")?).map_err(err)
}
pub fn string<'a>(v: &'a Value, k: &str) -> R<&'a str> {
    v[k].as_str()
        .filter(|s| !s.is_empty())
        .ok_or_else(|| format!("响应缺少 {k}"))
}
fn sha(v: &Value) -> R<String> {
    string(v, "sha").and_then(|s| {
        if valid_hash(s) {
            Ok(s.to_owned())
        } else {
            Err("提交号无效".into())
        }
    })
}
fn parse(v: &Value) -> R<Repo> {
    let name = string(v, "full_name")?;
    if name.split('/').count() != 2
        || !name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_./".contains(&b))
    {
        return Err("仓库标识异常".into());
    }
    if v["private"] != true || v["archived"] == true || v["permissions"]["push"] == false {
        return Err("请选择有写权限、未归档的私有仓库".into());
    }
    let (core, display) = crate::guide::metadata(v["description"].as_str().unwrap_or(""));
    Ok(Repo {
        id: v["id"].as_u64().ok_or("未知仓库")?,
        name: name.into(),
        branch: string(v, "default_branch")?.into(),
        purpose: String::new(),
        core,
        display,
    })
}
pub fn list(t: &str) -> R<Vec<Repo>> {
    let mut all = vec![];
    for page in 1..=100 {
        let v=get(t,&format!("user/repos?visibility=private&affiliation=owner,collaborator,organization_member&sort=updated&per_page=100&page={page}"))?;
        let rows = v.as_array().ok_or("仓库列表无法读取")?;
        all.extend(rows.iter().filter_map(|v| parse(v).ok()));
        if rows.len() < 100 {
            break;
        }
    }
    Ok(all)
}
pub fn repo(t: &str, id: u64) -> R<Repo> {
    parse(&get(t, &format!("repositories/{id}"))?)
}
pub fn create(t: &str, label: &str, core: bool) -> R<Repo> {
    let (name, description) = crate::guide::name(label, core)?;
    let v = api(
        t,
        "POST",
        "user/repos",
        json!({"name":name,"private":true,"auto_init":true,"description":description}),
    )
    .map_err(|e| {
        if e.contains("422") {
            "这个名字可能已被使用。请换个名字，或选择「使用已有库」。".into()
        } else {
            e
        }
    })?;
    let mut repo = parse(&v)?;
    repo.display = label.trim().into();
    Ok(repo)
}
fn enc(s: &str) -> String {
    s.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}
pub struct Github<'a> {
    pub token: &'a str,
    pub repo: &'a Repo,
}
impl Github<'_> {
    fn path(&self, s: &str) -> String {
        format!("repos/{}/{}", self.repo.name, s)
    }
    fn data(&self, s: &str) -> R<Value> {
        get(self.token, &self.path(s))
    }
    fn post(&self, s: &str, v: Value) -> R<Value> {
        api(self.token, "POST", &self.path(s), v)
    }
    fn validate(&self) -> R<()> {
        let r = parse(&get(self.token, &format!("repos/{}", self.repo.name))?)?;
        if r.id != self.repo.id || self.repo.branch != r.branch {
            return Err("云端仓库或默认分支已变化，未写入。请先核对。".into());
        }
        Ok(())
    }
}
impl Remote for Github<'_> {
    fn latest(&self) -> R<Revision> {
        self.validate()?;
        let c = self.data(&format!("commits/{}", enc(&self.repo.branch)))?;
        let head = sha(&c)?;
        let tree = sha(&c["commit"]["tree"])?;
        let rows = self.data(&format!("git/trees/{tree}?recursive=1"))?;
        if rows["truncated"] == true || sha(&rows)? != tree {
            return Err("云端目录不完整，已停止同步".into());
        }
        let mut items = Tree::new();
        for row in rows["tree"].as_array().ok_or("仓库目录无效")? {
            if row["type"] == "tree" {
                continue;
            }
            let path = string(row, "path")?;
            if path.split('/').any(excluded) {
                continue;
            }
            allowed(path, true)?;
            let mode = string(row, "mode")?;
            if !matches!(mode, "100644" | "100755") {
                return Err(format!("暂不支持链接或子模块 {path}"));
            }
            let size = row["size"].as_u64().ok_or("远端文件信息不完整")?;
            if size
                > if path.starts_with(META) {
                    5 * LIMIT
                } else {
                    LIMIT
                }
            {
                return Err(format!("{path} 超过单文件上限，请选择更小的资料库"));
            }
            items.insert(
                path.into(),
                Entry {
                    sha: sha(row)?,
                    size,
                    mode: mode.into(),
                },
            );
        }
        Ok(Revision {
            head,
            tree,
            items,
            checked: now(),
        })
    }
    fn fetch(&self, id: &str) -> R<Vec<u8>> {
        if !valid_hash(id) {
            return Err("无效文件编号".into());
        }
        let v = self.data(&format!("git/blobs/{id}"))?;
        if v["encoding"] != "base64" || sha(&v)? != id {
            return Err("文件格式无法确认".into());
        }
        B64.decode(
            v["content"]
                .as_str()
                .ok_or("无法读取文件")?
                .replace(['\r', '\n'], ""),
        )
        .map_err(err)
    }
    fn commit(&self, dir: &Path, r: &Revision, items: &Tree) -> R<Revision> {
        let mut rows = vec![];
        let mut known = std::collections::HashSet::new();
        for entry in r.items.values() {
            known.insert(entry.sha.clone());
        }
        for k in delta(&r.items, items) {
            allowed(&k, true)?;
            if let Some(e) = items.get(&k) {
                if known.insert(e.sha.clone()) {
                    let data = bytes(dir, e)?;
                    let res = self.post(
                        "git/blobs",
                        json!({"encoding":"base64","content":B64.encode(data)}),
                    )?;
                    if sha(&res)? != e.sha {
                        return Err(format!("上传 {k} 后校验不一致"));
                    }
                }
                rows.push(json!({"path":k,"mode":e.mode,"type":"blob","sha":e.sha}));
            } else {
                rows.push(json!({"path":k,"mode":r.items[&k].mode,"type":"blob","sha":null}));
            }
        }
        let tree = sha(&self.post("git/trees", json!({"base_tree":r.tree,"tree":rows}))?)?;
        let head = sha(&self.post(
            "git/commits",
            json!({"message":"Sync workspace via OrchRoam Next","tree":tree,"parents":[r.head]}),
        )?)?;
        Ok(Revision {
            head,
            tree,
            items: items.clone(),
            checked: now(),
        })
    }
    fn advance(&self, old: &str, new: &str) -> R<()> {
        self.validate()?;
        let branch = self
            .repo
            .branch
            .split('/')
            .map(enc)
            .collect::<Vec<_>>()
            .join("/");
        let current = self.data(&format!("git/ref/heads/{branch}"))?;
        if sha(&current["object"])? != old {
            return Err("提交前云端版本已改变".into());
        }
        let v = api(
            self.token,
            "PATCH",
            &self.path(&format!("git/refs/heads/{branch}")),
            json!({"sha":new,"force":false}),
        )?;
        if sha(&v["object"])? != new {
            return Err("远端提交未确认".into());
        }
        Ok(())
    }
    fn contains(&self, ancestor: &str, head: &str) -> R<bool> {
        if !valid_hash(ancestor) || !valid_hash(head) {
            return Err("版本标识无效".into());
        }
        let v = self.data(&format!("compare/{ancestor}...{head}?per_page=1"))?;
        Ok(matches!(v["status"].as_str(), Some("ahead" | "identical")))
    }
}
