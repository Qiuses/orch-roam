use crate::api_vault;
use crate::harnesses;
use crate::roam_ops::home_dir;
use chrono::Local;
use serde::{Deserialize, Serialize};
use std::fs::{self, OpenOptions};
use std::io::Write;
use fs2::FileExt;
use crate::memory_store::atomic_write;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::thread;
use std::time::{SystemTime, UNIX_EPOCH};

const STALL_THRESHOLD_MS: i64 = 180_000; // 3 minutes without update -> stalled alert

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobRecord {
    pub id: String,
    #[serde(default)]
    pub flow_id: Option<String>,
    #[serde(default)]
    pub group_name: String,
    #[serde(default)]
    pub role: String,
    pub target: String, // "codex" | "antigravity" | "claude" | "opencode" | "workbuddy" | "api:<id>"
    #[serde(default)]
    pub model: String,
    pub prompt: String,
    #[serde(default)]
    pub cwd: String,
    #[serde(default)]
    pub worktree_path: Option<String>,
    #[serde(default)]
    pub base_commit: Option<String>,
    #[serde(default)]
    pub quick: bool,
    pub readonly: bool,
    #[serde(default)]
    pub supervised: bool,
    /// running, cancelling, interrupted, done, failed or cancelled
    pub status: String,
    pub started_at_ms: i64,
    pub updated_at_ms: i64,
    #[serde(default)]
    pub finished_at_ms: i64,
    #[serde(default)]
    pub duration_ms: i64,
    #[serde(default)]
    pub output: String,
    #[serde(default)]
    pub error: String,
    #[serde(default)]
    pub diff_summary: String,
    #[serde(default)]
    pub stalled: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowGroup {
    pub name: String,
    pub job_ids: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct FlowRecord {
    pub id: String,
    pub goal: String,
    #[serde(default)]
    pub template_id: String,
    pub created_at_ms: i64,
    pub groups: Vec<FlowGroup>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BoardMessage {
    pub id: String,
    #[serde(default)]
    pub flow_id: String,
    pub ts: String,
    pub from_role: String,
    #[serde(default)]
    pub to_role: String,
    pub kind: String, // "brief" | "report" | "review" | "alert"
    pub content: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TraceRecord {
    pub id: String,
    pub ts_ms: i64,
    pub ts: String,
    pub target: String,
    pub model: String,
    pub duration_ms: i64,
    pub est_tokens: Option<u64>,
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub kind: String,
    #[serde(default)]
    pub spawn_ms: Option<i64>,
    #[serde(default)]
    pub first_output_ms: Option<i64>,
    #[serde(default)]
    pub quick: bool,
    pub ok: bool,
    pub summary: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct JobsBoardSnapshot {
    pub jobs: Vec<JobRecord>,
    pub flows: Vec<FlowRecord>,
    pub board: Vec<BoardMessage>,
    pub traces: Vec<TraceRecord>,
    pub running_count: usize,
    pub total_tokens_est: u64,
    pub total_calls: usize,
    pub unknown_usage: usize,
    pub warnings: Vec<String>,
    pub active_calls: Vec<LiveCall>,
}

fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

pub fn gen_id(prefix: &str) -> String {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let seq = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{prefix}-{:x}-{:x}-{seq:x}", now_ms(), std::process::id())
}

pub fn jobs_root() -> PathBuf {
    home_dir().join(".orchroam-jobs")
}

fn jobs_dir() -> PathBuf {
    jobs_root().join("jobs")
}

fn flows_dir() -> PathBuf {
    jobs_root().join("flows")
}

fn board_path() -> PathBuf {
    jobs_root().join("board.jsonl")
}

fn traces_path() -> PathBuf {
    jobs_root().join("traces.jsonl")
}

fn ensure_dirs() {
    let _ = fs::create_dir_all(jobs_dir());
    let _ = fs::create_dir_all(flows_dir());
}

// Cross-process liveness. The OS releases the lock even if a host kills the
// MCP process. Never infer completion (or retry a write) from elapsed time.
struct Lease {
    path: PathBuf,
    _file: fs::File,
}

impl Lease {
    fn start(id: &str) -> Result<Self, String> {
        let path = jobs_root().join(format!("{id}.lock"));
        let file = OpenOptions::new().create_new(true).write(true).open(&path)
            .map_err(|e| format!("无法登记调用状态: {e}"))?;
        file.lock_exclusive().map_err(|e| e.to_string())?;
        Ok(Self { path, _file: file })
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn worker_gone(id: &str) -> bool {
    let path = jobs_root().join(format!("{id}.lock"));
    match OpenOptions::new().write(true).open(&path) {
        Ok(f) => f.try_lock_exclusive().is_ok(),
        Err(e) => e.kind() == std::io::ErrorKind::NotFound,
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct LiveCall {
    pub id: String,
    pub source: String,
    pub target: String,
    pub model: String,
    pub started_at_ms: i64,
}

pub struct SyncActivity {
    _lease: Lease,
    path: PathBuf,
}

impl SyncActivity {
    pub fn start(host: &str, target: &str, model: &str) -> Option<Self> {
        ensure_dirs();
        let id = gen_id("sync");
        let lease = Lease::start(&id).ok()?;
        let path = jobs_root().join("active").join(format!("{id}.json"));
        let call = LiveCall {
            id, source: host.into(), target: target.into(), model: model.into(), started_at_ms: now_ms(),
        };
        atomic_write(&path, &serde_json::to_string(&call).ok()?).ok()?;
        Some(Self { _lease: lease, path })
    }
}

impl Drop for SyncActivity {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

fn live_calls(warnings: &mut Vec<String>) -> Vec<LiveCall> {
    let mut active = vec![];
    let dir = jobs_root().join("active");
    if !dir.exists() { return active; }
    let Ok(entries) = fs::read_dir(&dir) else {
        warnings.push("无法读取正在进行的同步调用".into());
        return active;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        let Some(id) = path.file_stem().and_then(|s| s.to_str()) else { continue };
        if !id.starts_with("sync-") || path.extension().is_none_or(|x| x != "json") { continue; }
        let Ok(bytes) = fs::read(&path) else { continue };
        if worker_gone(id) {
            let _ = fs::remove_file(&path);
            let _ = fs::remove_file(jobs_root().join(format!("{id}.lock")));
        } else if let Ok(call) = serde_json::from_slice(&bytes) {
            active.push(call);
        }
    }
    active.sort_by_key(|c: &LiveCall| std::cmp::Reverse(c.started_at_ms));
    active
}

fn job_lock() -> Result<fs::File, String> {
    let file = OpenOptions::new().create(true).write(true).truncate(false)
        .open(jobs_root().join(".jobs.lock")).map_err(|e| e.to_string())?;
    file.lock_exclusive().map_err(|e| e.to_string())?;
    Ok(file)
}

fn save_job(job: &JobRecord) -> Result<(), String> {
    let txt = serde_json::to_string(&job).map_err(|e| e.to_string())?;
    atomic_write(&jobs_dir().join(format!("{}.json", job.id)), &txt)
}

pub fn cancel_requested(id: &str) -> bool {
    jobs_dir().join(format!("{id}.cancel")).exists()
}

pub fn load_job(job_id: &str) -> Option<JobRecord> {
    if !job_id.starts_with("job-") || !job_id.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-') {
        return None;
    }
    let raw = fs::read_to_string(jobs_dir().join(format!("{}.json", job_id))).ok()?;
    let mut job: JobRecord = serde_json::from_str(&raw).ok()?;
    if job.id != job_id { return None; }
    if job.supervised && matches!(job.status.as_str(), "running" | "cancelling") && worker_gone(job_id) {
        // Completion may have been published between our first read and the lock probe.
        let raw = fs::read_to_string(jobs_dir().join(format!("{}.json", job_id))).ok()?;
        job = serde_json::from_str(&raw).ok()?;
        if matches!(job.status.as_str(), "running" | "cancelling") {
            job.status = "interrupted".into();
            job.error = "主控进程已退出或任务结果保存失败。外部进程可能仍在执行，请先核对结果，避免重复写入。".into();
        }
    }
    if job.status == "running" {
        let elapsed = now_ms() - job.updated_at_ms;
        job.duration_ms = now_ms() - job.started_at_ms;
        job.stalled = elapsed > STALL_THRESHOLD_MS;
    }
    Some(job)
}

pub fn save_flow(flow: &FlowRecord) -> Result<(), String> {
    let txt = serde_json::to_string(flow).map_err(|e| e.to_string())?;
    atomic_write(&flows_dir().join(format!("{}.json", flow.id)), &txt)
}

fn append(path: &Path, item: &impl Serialize) -> std::io::Result<()> {
    let mut bytes = serde_json::to_vec(item)?;
    bytes.push(b'\n');
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    file.lock_exclusive()?;
    file.write_all(&bytes)
}

pub fn post_board_message(flow_id: &str, from_role: &str, to_role: &str, kind: &str, content: &str) {
    ensure_dirs();
    let msg = BoardMessage {
        id: gen_id("msg"),
        flow_id: flow_id.to_string(),
        ts: Local::now().format("%H:%M:%S").to_string(),
        from_role: from_role.to_string(),
        to_role: to_role.to_string(),
        kind: kind.to_string(),
        content: content.chars().take(600).collect(),
    };
    if let Err(e) = append(&board_path(), &msg) { eprintln!("协作留言保存失败: {e}"); }
}

pub fn record_trace(target: &str, model: &str, duration_ms: i64, est_tokens: u64, ok: bool, summary: &str) {
    write_trace(TraceRecord {
        id: gen_id("tr"), ts_ms: now_ms(), ts: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        target: target.into(), model: model.into(), duration_ms, est_tokens: Some(est_tokens),
        ok, summary: summary.chars().take(160).collect(), source: String::new(), kind: "memory".into(),
        spawn_ms: None, first_output_ms: None, quick: false,
    });
}

fn write_trace(rec: TraceRecord) {
    ensure_dirs();
    if let Err(e) = append(&traces_path(), &rec) { eprintln!("调用追踪保存失败: {e}"); }
}

pub fn trace_result(host: &str, target: &str, model: &str, duration_ms: i64,
    tokens: Option<u64>, result: &Result<String,String>, dispatch: &harnesses::Dispatch) {
    // Never persist CLI stderr, prompts, model output, credentials or paths in telemetry.
    let summary = match result {
        Ok(_) => "已完成",
        Err(e) if e.contains("原生依赖") => "原生依赖缺失，请检查 Codex 安装与架构",
        Err(e) if e.contains("未安装") || e.contains("启动 ") => "无法启动 CLI",
        Err(e) if e.contains("工作目录") || e.contains("隔离") => "工作目录或隔离检查失败",
        Err(e) if e.contains("取消") => "已取消",
        Err(e) if e.contains("未解锁") || e.contains("401") || e.contains("403") => "请检查授权",
        Err(e) if e.contains("防递归") || e.contains("手动关闭") => "委派被拦截",
        Err(e) if e.contains("unknown flag") || e.contains("unexpected argument") => "CLI 参数不兼容",
        Err(e) if e.contains("timeout") || e.contains("timed out") => "请求超时",
        Err(_) => "调用失败，请在发起端查看详情",
    };
    write_trace(TraceRecord {
        id: dispatch.job_id.map(String::from).unwrap_or_else(||gen_id("tr")),
        ts_ms: now_ms(), ts: Local::now().format("%Y-%m-%d %H:%M:%S").to_string(),
        source: host.into(), kind: if dispatch.job_id.is_some() { "async" } else { "sync" }.into(),
        target: target.into(), model: if model.is_empty() {"default"} else {model}.into(),
        duration_ms, est_tokens: tokens, ok: result.is_ok(), summary: summary.into(),
        spawn_ms: dispatch.spawn_ms, first_output_ms: dispatch.first_output_ms, quick: dispatch.quick,
    });
}

fn git_text(cwd: &Path, args: &[&str]) -> Option<String> {
    let o = Command::new("git").current_dir(cwd).args(args).output().ok()?;
    o.status.success().then(|| String::from_utf8_lossy(&o.stdout).trim().to_owned())
}

fn create_worktree(cwd: &Path, id: &str) -> Result<(PathBuf, String), String> {
    if !cwd.join(".git").exists() {
        return Err("隔离失败，请指定已有提交的 Git 仓库根目录。未在原目录执行。".into());
    }
    let base = git_text(cwd, &["rev-parse", "--verify", "HEAD"])
        .ok_or("隔离失败，无法读取 HEAD，请检查 Git 和仓库的首次提交。")?;
    let path = std::env::temp_dir().join(format!("orch-wt-{id}"));
    let out = Command::new("git").current_dir(cwd).args(["worktree","add","--detach"])
        .arg(&path).arg(&base).output().map_err(|e| format!("隔离失败，无法启动 Git: {e}"))?;
    if !out.status.success() || !path.is_dir() {
        return Err("隔离失败，请确认 git worktree 可用、临时目录可写。未在原目录执行。".into());
    }
    Ok((path, base))
}

// Never delete a directory ourselves. Git alone may remove an unchanged detached
// worktree with the original HEAD, including no ignored/untracked work products.
fn release_clean_tree(job: &JobRecord) -> bool {
    let Some(wt) = job.worktree_path.as_deref().map(Path::new) else { return true };
    match wt.try_exists() {
        Ok(false) => return true,
        Err(_) => return false,
        Ok(true) => {}
    }
    let Some(base) = job.base_commit.as_deref() else { return false };
    if wt != std::env::temp_dir().join(format!("orch-wt-{}", job.id))
        || git_text(wt, &["rev-parse", "HEAD"]).as_deref() != Some(base)
        || git_text(wt, &["status", "--porcelain", "--ignored", "--untracked-files=all"]).as_deref() != Some("")
    {
        return false;
    }
    Command::new("git").current_dir(&job.cwd)
        .args(["worktree", "remove"]).arg(wt).output().is_ok_and(|o| o.status.success())
}

static WORKERS: std::sync::Mutex<Vec<thread::JoinHandle<()>>> = std::sync::Mutex::new(Vec::new());

// A graceful stdio EOF should not discard the results of acknowledged jobs.
pub fn drain_workers() {
    let workers = std::mem::take(&mut *WORKERS.lock().unwrap_or_else(|e| e.into_inner()));
    for worker in workers { let _ = worker.join(); }
}

#[allow(clippy::too_many_arguments)]
pub fn spawn_async_job(
    orch_home: PathBuf,
    current_host: String,
    target: String,
    prompt: String,
    model: Option<String>,
    cwd: Option<String>,
    readonly: bool,
    isolate_workspace: bool,
    quick: bool,
    flow_id: Option<String>,
    group_name: Option<String>,
    role: Option<String>,
) -> Result<JobRecord, String> {
    if prompt.trim().is_empty() {
        return Err("任务 prompt 不能为空".to_string());
    }
    ensure_dirs();
    let job_id = gen_id("job");
    let lease = Lease::start(&job_id)?;
    let started = now_ms();
    let effective_cwd = cwd
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| orch_home.to_string_lossy().to_string());

    if target.trim().is_empty() { return Err("请指定委派目标 target".into()); }
    if quick && (!readonly || harnesses::normalize_host(&target) != "codex") {
        return Err("quick 仅适用于 Codex 只读委派".into());
    }
    let (worktree, base_commit) = if isolate_workspace && !readonly {
        match create_worktree(Path::new(&effective_cwd), &job_id) {
            Ok((wt, base)) => (Some(wt), Some(base)),
            Err(e) => {
                trace_result(&current_host, &target, model.as_deref().unwrap_or_default(),
                    now_ms() - started, None, &Err(e.clone()),
                    &harnesses::Dispatch { job_id: Some(&job_id), quick, ..Default::default() });
                post_board_message(flow_id.as_deref().unwrap_or(""), "@system", &current_host, "alert", &e);
                return Err(e);
            }
        }
    } else { (None, None) };

    let role_label = role
        .filter(|s| !s.trim().is_empty())
        .unwrap_or_else(|| format!("@{}", target));
    let grp = group_name.unwrap_or_else(|| "独立委派".to_string());

    let job = JobRecord {
        id: job_id.clone(),
        flow_id: flow_id.clone(),
        group_name: grp,
        role: role_label.clone(),
        target: target.clone(),
        model: model.clone().unwrap_or_default(),
        prompt: prompt.clone(),
        cwd: effective_cwd.clone(),
        worktree_path: worktree.as_ref().map(|p| p.to_string_lossy().to_string()),
        readonly,
        base_commit,
        quick,
        supervised: true,
        status: "running".to_string(),
        started_at_ms: started,
        updated_at_ms: started,
        finished_at_ms: 0,
        duration_ms: 0,
        output: String::new(),
        error: String::new(),
        diff_summary: String::new(),
        stalled: false,
    };
    if let Err(e) = save_job(&job) {
        release_clean_tree(&job);
        return Err(format!("无法保存任务，未执行: {e}"));
    }

    post_board_message(
        flow_id.as_deref().unwrap_or(""),
        &format!("@{}", current_host),
        &role_label,
        "brief",
        &format!(
            "派发任务 {} 给 {}（{}）",
            job.id, target,
            if worktree.is_some() { "独立 worktree" } else if readonly { "只读" } else { "读写" }
        ),
    );

    let bg_job = job.clone();
    let run_cwd = worktree
        .as_ref()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_else(|| effective_cwd.clone());

    let worker = thread::spawn(move || {
        let _lease = lease;
        let mut dispatch = harnesses::Dispatch { job_id: Some(&bg_job.id), quick, ..Default::default() };
        let mut tokens = None;
        let mut actual_model = bg_job.model.clone();
        let res = if cancel_requested(&bg_job.id) {
            Err("用户取消".to_owned())
        } else if let Some(api_id) = bg_job.target.strip_prefix("api:") {
            api_vault::enabled_entry(&orch_home, api_id).and_then(|entry| {
                actual_model = entry.model_id.clone();
                api_vault::request(&entry, &bg_job.prompt, None, &mut tokens)
            })
        } else {
            harnesses::delegate_to_sub_harness(
                &orch_home,
                &current_host,
                &bg_job.target,
                &bg_job.prompt,
                if bg_job.model.is_empty() { None } else { Some(bg_job.model.as_str()) },
                Some(&run_cwd),
                bg_job.readonly,
                &mut dispatch,
            )
        };

        let finished = now_ms();
        let dur = (finished - bg_job.started_at_ms).max(1);
        let mut latest = bg_job.clone();
        latest.finished_at_ms = finished;
        latest.updated_at_ms = finished;
        latest.duration_ms = dur;
        latest.model = actual_model;
        if let Some(ref wt) = latest.worktree_path {
            latest.diff_summary = git_text(Path::new(wt), &["status","--short"]).unwrap_or_default();
            if let Some(base) = &latest.base_commit {
                if let Some(diff) = git_text(Path::new(wt), &["diff","--stat",base]) {
                    latest.diff_summary.push_str(&format!("\n{diff}"));
                }
            }
        }

        let Ok(_guard) = job_lock() else { eprintln!("无法锁定任务 {}", latest.id); return };
        let cancelled = cancel_requested(&latest.id);
        let result = if cancelled { Err("已取消等待。外部服务或子进程可能仍在运行，请在重派前核对结果。".into()) } else { res };
        trace_result(&current_host, &latest.target, &latest.model, dur, tokens, &result, &dispatch);
        let (kind, summary) = match result {
            Ok(out) => {
                latest.status = "done".into();
                latest.output = out;
                ("report", "已完成")
            }
            Err(err) => {
                latest.status = if cancelled { "cancelled" } else { "failed" }.into();
                latest.error = err;
                ("alert", if cancelled { "已取消等待" } else { "执行失败" })
            }
        };
        if let Err(e) = save_job(&latest) {
            post_board_message("", "@system", &current_host, "alert", &format!("任务结果保存失败: {e}"));
            return;
        }
        if cancelled { let _ = fs::remove_file(jobs_dir().join(format!("{}.cancel", latest.id))); }
        post_board_message(latest.flow_id.as_deref().unwrap_or(""), &latest.role,
            &format!("@{}", current_host), kind, &format!("{} {}（{:.1}s）", latest.id, summary, dur as f64 / 1000.0));
    });
    let mut workers = WORKERS.lock().unwrap_or_else(|e| e.into_inner());
    workers.retain(|w| !w.is_finished());
    workers.push(worker);
    Ok(job)
}

pub fn cancel_job(job_id: &str) -> Result<String, String> {
    let _guard = job_lock()?;
    let mut job = load_job(job_id).ok_or_else(|| format!("未找到任务 {}", job_id))?;
    if job.status != "running" { return Err("只能取消运行中的任务".into()); }
    fs::write(jobs_dir().join(format!("{job_id}.cancel")), "").map_err(|e| e.to_string())?;
    job.status = "cancelling".into();
    job.stalled = false;
    save_job(&job)?;
    Ok(format!("已请求取消 {job_id}。外部服务可能继续执行，隔离目录已保留。"))
}

pub fn retry_job_with_target(
    orch_home: PathBuf,
    current_host: String,
    job_id: &str,
    new_target: String,
    new_model: Option<String>,
) -> Result<JobRecord, String> {
    let old = load_job(job_id).ok_or_else(|| format!("未找到原任务 {}", job_id))?;
    if !matches!(old.status.as_str(), "failed" | "cancelled") {
        return Err("请先取消原任务，确认结束后再重派，避免重复执行。".into());
    }
    if old.status == "cancelled" && !old.readonly {
        return Err("取消的写任务可能仍在执行。请核对原目录后单独发起新任务。".into());
    }
    let quick = old.quick && harnesses::normalize_host(&new_target) == "codex";
    post_board_message(
        old.flow_id.as_deref().unwrap_or(""),
        "@user",
        &format!("@{}", new_target),
        "brief",
        &format!("将原任务 {} 从 {} 切换至 {} 续跑", job_id, old.target, new_target),
    );
    spawn_async_job(
        orch_home,
        current_host,
        new_target,
        old.prompt,
        new_model,
        Some(old.cwd),
        old.readonly,
        old.worktree_path.is_some(),
        quick,
        old.flow_id,
        Some(old.group_name),
        Some(old.role),
    )
}

pub fn clear_finished_jobs() -> usize {
    let Ok(_guard) = job_lock() else { return 0 };
    let mut removed = 0;
    if let Ok(entries) = fs::read_dir(jobs_dir()) {
        for e in entries.flatten() {
            let p = e.path();
            if p.extension().is_none_or(|x| x != "json") { continue; }
            let Some(job) = p.file_stem().and_then(|s| s.to_str()).and_then(load_job) else { continue };
            if matches!(job.status.as_str(), "done" | "failed" | "cancelled" | "interrupted")
                && !(matches!(job.status.as_str(), "cancelled" | "interrupted") && job.worktree_path.as_ref().is_some_and(|p| Path::new(p).exists()))
                && release_clean_tree(&job) && fs::remove_file(p).is_ok()
            {
                let _ = fs::remove_file(jobs_root().join(format!("{}.lock",job.id)));
                let _ = fs::remove_file(jobs_dir().join(format!("{}.cancel",job.id)));
                removed += 1;
            }
        }
    }
    removed
}

fn read_log<T: serde::de::DeserializeOwned>(path: PathBuf, label: &str, warnings: &mut Vec<String>) -> Vec<T> {
    match fs::read_to_string(path) {
        Ok(data) => {
            let mut invalid = 0;
            let rows = data.lines().filter(|line| !line.trim().is_empty()).filter_map(|line|
                serde_json::from_str(line).map_err(|_| invalid += 1).ok()).collect();
            if invalid > 0 { warnings.push(format!("{label}有 {invalid} 条记录无法解析")); }
            rows
        }
        Err(e) => {
            if e.kind() != std::io::ErrorKind::NotFound { warnings.push(format!("{label}读取失败: {e}")); }
            Vec::new()
        }
    }
}

fn read_records<T>(dir: PathBuf, label: &str, warnings: &mut Vec<String>, load: impl Fn(&Path) -> Option<T>) -> Vec<T> {
    let mut records = vec![];
    let mut failed = 0;
    match fs::read_dir(dir) {
        Ok(entries) => for e in entries {
            let Ok(e) = e else { failed += 1; continue };
            let path = e.path();
            if path.extension().is_some_and(|x| x == "json") {
                if let Some(r) = load(&path) { records.push(r); } else { failed += 1; }
            }
        },
        Err(e) => warnings.push(format!("{label}目录读取失败: {e}")),
    }
    if failed > 0 { warnings.push(format!("{label}有 {failed} 条记录无法读取")); }
    records
}

pub fn snapshot_board() -> JobsBoardSnapshot {
    ensure_dirs();
    let mut warnings = vec![];
    let active_calls = live_calls(&mut warnings);
    let mut jobs = read_records(jobs_dir(), "任务", &mut warnings, |p| load_job(p.file_stem()?.to_str()?));
    jobs.sort_by_key(|j| std::cmp::Reverse(j.started_at_ms));
    let running = |j: &JobRecord| matches!(j.status.as_str(), "running" | "cancelling");
    let running_count = jobs.iter().filter(|j| running(j)).count();
    let mut recent = 0;
    jobs.retain(|j| running(j) || { recent += 1; recent <= 60 });
    let mut flows: Vec<FlowRecord> = read_records(flows_dir(), "工作流", &mut warnings,
        |p| serde_json::from_slice(&fs::read(p).ok()?).ok());
    flows.sort_by_key(|f| std::cmp::Reverse(f.created_at_ms));
    flows.truncate(10);
    let mut board = read_log(board_path(), "留言", &mut warnings);
    board.reverse();
    board.truncate(80);
    let mut traces: Vec<TraceRecord> = read_log(traces_path(), "追踪", &mut warnings);
    let total_calls = traces.len();
    let unknown_usage = traces.iter().filter(|t| t.est_tokens.is_none()).count();
    let total_tokens_est = traces.iter().filter_map(|t| t.est_tokens).sum();
    traces.reverse();
    traces.truncate(60);
    JobsBoardSnapshot {
        active_calls,
        warnings,
        unknown_usage,
        jobs,
        flows,
        board,
        traces,
        running_count,
        total_tokens_est,
        total_calls,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cleanup_requires_clean_tree_and_unchanged_head() {
        let id = gen_id("job");
        let repo = std::env::temp_dir().join(format!("orch-test-{id}"));
        fs::create_dir(&repo).unwrap();
        git_text(&repo, &["init", "-q"]).unwrap();
        let commit = ["-c", "user.name=fixture", "-c", "user.email=test@example.org",
            "-c", "commit.gpgsign=false", "commit", "--allow-empty", "-qm", "fixture"];
        git_text(&repo, &commit).unwrap();
        let (wt, base) = create_worktree(&repo, &id).unwrap();
        let job: JobRecord = serde_json::from_value(serde_json::json!({
            "id":id, "cwd":repo, "worktree_path":wt, "base_commit":base, "readonly":false,
            "prompt":"test", "target":"fixture", "started_at_ms":0, "updated_at_ms":0, "status":"done"
        })).unwrap();
        fs::write(wt.join("file"), "pending").unwrap();
        assert!(!release_clean_tree(&job));
        git_text(&wt, &["add", "file"]).unwrap();
        assert!(!release_clean_tree(&job));
        git_text(&wt, &commit).unwrap();
        assert!(!release_clean_tree(&job));
        assert_eq!(fs::read_to_string(wt.join("file")).unwrap(), "pending");
        git_text(&wt, &["checkout", "--detach", &base]).unwrap();
        assert!(release_clean_tree(&job));
        assert!(!wt.exists());
        fs::remove_dir_all(repo).unwrap();
    }
}
