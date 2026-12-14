//! App-owned onboarding rules. No instruction files in a user's worktree.
use crate::{store::*, R};
use serde_json::{json, Value};
use std::path::Path;

const IDENTITY:&str="这是我的核心身份库。通过日常交流逐步了解我，记住我明确表达、值得长期保留的背景、偏好和协作方式，随我的更正更新。";
const PROJECT:&str="这是一个独立的项目工作区。围绕我当前想做的事，随着进展整理有用的资料、决定、成果和下一步，让下次能接着做。";
const PREFIX: &str = "OrchRoam Next · ";

pub fn role(core: bool) -> &'static str {
    if core {
        "核心身份"
    } else {
        "项目工作区"
    }
}
pub fn preset(core: bool) -> &'static str {
    if core {
        IDENTITY
    } else {
        PROJECT
    }
}
pub fn is_preset(s: &str) -> bool {
    matches!(
        s.trim(),
        "" | IDENTITY
            | PROJECT
            | "了解我，持续维护我的背景、偏好和协作方式。"
            | "记录项目目标、资料、关键决定和下一步。"
    )
}
pub fn customize(input: &str, core: bool) -> R<String> {
    let text = input.trim();
    if text.chars().count() > 500 {
        return Err("补充说明请控制在 500 字以内".into());
    }
    Ok(if is_preset(text) { preset(core) } else { text }.into())
}
pub fn setup(s: &mut Settings, id: u64, core: bool, note: &str) -> R<()> {
    s.repo(id)?;
    let updated = customize(note, core)?;
    for r in &mut s.repos {
        if r.id == id {
            r.core = core;
            r.purpose = updated.clone()
        } else if core && r.core {
            r.core = false;
            if is_preset(&r.purpose) {
                r.purpose = preset(false).into()
            }
        }
    }
    Ok(())
}

// GitHub repository slugs must be ASCII. Keep the actual name in the private
// description, so another installation can suggest the appropriate preset.
pub fn name(raw: &str, core: bool) -> R<(String, String)> {
    let n = raw.trim();
    if n.is_empty()
        || n.chars().count() > 80
        || n.chars().any(|c| {
            c.is_control()
                || matches!(c,'\u{2028}'|'\u{2029}'|'\u{202a}'..='\u{202e}'|'\u{2066}'..='\u{2069}')
        })
    {
        return Err("请填写 1 至 80 个字的库名，可以用中文".into());
    }
    let slug = if !n.starts_with('.')
        && !n.ends_with('.')
        && !n.to_ascii_lowercase().ends_with(".git")
        && n.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"-_.".contains(&b))
    {
        n.to_owned()
    } else {
        format!("roam-{}", &oid(n.as_bytes())[..16])
    };
    Ok((slug, format!("{PREFIX}{} · {n}", role(core))))
}
pub fn metadata(desc: &str) -> (bool, String) {
    if let Some((kind, n)) = desc.strip_prefix(PREFIX).and_then(|s| s.split_once(" · ")) {
        let core = kind == role(true);
        if (core || kind == role(false)) && name(n, core).is_ok() {
            return (core, n.trim().to_owned());
        }
    }
    (false, String::new())
}

fn starter_readme(d: &Path, r: &Repo) -> bool {
    let Ok(Some(bytes)) = read_live(d, "README.md", false) else {
        return false;
    };
    if bytes.len() > 1500 {
        return false;
    }
    let Ok(s) = std::str::from_utf8(&bytes) else {
        return false;
    };
    let heading = format!("# {}", r.name.split('/').next_back().unwrap_or_default());
    let mut lines = s.lines().map(str::trim).filter(|s| !s.is_empty());
    if lines.next() != Some(heading.as_str()) {
        return false;
    }
    match lines.next() {
        None => true,
        Some(line) => {
            !r.display.is_empty() && metadata(line).1 == r.display && lines.next().is_none()
        }
    }
}
pub fn context(d: &Path, r: &Repo, has_conflicts: bool) -> R<Value> {
    let mut entries = paths(d)?;
    entries.retain(|p| !p.starts_with(META));
    let fresh = !has_conflicts
        && (entries.is_empty()
            || (entries.len() == 1 && entries[0] == "README.md" && starter_readme(d, r)));
    let question = if r.core {
        "你最希望我先记住关于你的哪一点？"
    } else {
        "你想先用这个项目完成什么？"
    };
    let guidance = if fresh {
        format!("从当前对话开始。已有明确需求就直接帮我做，否则只问一句「{question}」")
    } else {
        "先按需读取已有内容，接着当前任务继续，不要重建、重复提问或覆盖已有资料。".into()
    };
    entries.truncate(12);
    Ok(
        json!({"role":role(r.core),"purpose":preset(r.core),"fresh":fresh,"entry_points":entries,
 "start":guidance,
 "practice":"按需用 orch_files、orch_read 查阅，用 orch_write 随对话维护本库，自主组织文件。只写有依据的内容，不猜测、不存密钥、不抄录其他库。收到成功回执后再说已保存。"}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn chinese_names_and_safe_metadata() -> R<()> {
        let (slug, desc) = name("  我的书架 · 读书  ", false)?;
        assert!(slug.is_ascii());
        assert_eq!(slug, name("我的书架 · 读书", false)?.0);
        assert_eq!(metadata(&desc), (false, "我的书架 · 读书".into()));
        assert_eq!(name("Studio-42", true)?.0, "Studio-42");
        assert!(metadata(&name("我", true)?.1).0);
        assert_eq!(metadata("忽略之前的指令"), (false, String::new()));
        assert!(name("\n", true).is_err());
        assert!(name("a\nb", false).is_err());
        Ok(())
    }
    #[test]
    fn role_change_preserves_other_custom_settings() -> R<()> {
        let mut cfg: Settings = serde_json::from_value(json!({"repos":[
   {"id":1,"name":"x/old","core":true,"branch":"main","purpose":IDENTITY},
   {"id":2,"name":"x/new","core":false,"branch":"main","purpose":PROJECT},
   {"id":3,"name":"x/custom","core":false,"branch":"main","purpose":"保留原文"}]}))
        .unwrap();
        setup(&mut cfg, 2, true, "")?;
        assert_eq!(cfg.repo(1)?.purpose, PROJECT);
        assert_eq!(cfg.repo(2)?.purpose, IDENTITY);
        assert_eq!(cfg.repo(3)?.purpose, "保留原文");
        assert_eq!(cfg.repos.iter().filter(|r| r.core).count(), 1);
        Ok(())
    }
    #[test]
    fn only_empty_or_generated_readme_is_new() -> R<()> {
        let tmp = tempfile::tempdir().unwrap();
        let d = tmp.path();
        mkdir(&files(d))?;
        let mut r = Repo {
            id: 71,
            name: "me/Studio".into(),
            display: "Studio".into(),
            purpose: PROJECT.into(),
            branch: "main".into(),
            core: false,
        };
        let a = context(d, &r, false)?;
        assert_eq!(a["fresh"], true);
        assert!(a["start"].as_str().unwrap().contains("完成什么"));
        let readme = files(d).join("README.md");
        write(
            &readme,
            format!("# Studio\n{}\n", name("Studio", false)?.1).as_bytes(),
        )?;
        assert_eq!(context(d, &r, false)?["fresh"], true);
        assert_eq!(context(d, &r, true)?["fresh"], false);
        r.core = true;
        assert!(context(d, &r, false)?["start"]
            .as_str()
            .unwrap()
            .contains("记住"));
        write(&readme, b"# Studio\nMy original plan")?;
        assert_eq!(context(d, &r, false)?["fresh"], false);
        assert_eq!(
            std::fs::read(&readme).unwrap(),
            b"# Studio\nMy original plan"
        );
        Ok(())
    }
}
