#!/usr/bin/env python3
"""roam.py: Single unified, zero-residue roaming launcher for Personal Orchestrator.

State machine:
- On start, detects whether `my-orchestrator` is already mounted in WorkBuddy.
  * If ALREADY mounted -> jumps directly to Step 5 (Exit & optional cloud push + wipe).
  * If NOT mounted     -> runs Steps 1 -> 2 -> 3 -> 4 -> waits for `exit` -> Step 5.

Security guarantees:
- Token is read via hidden getpass (no echo, no shell history).
- Passed to git via ephemeral 0700 GIT_ASKPASS with `-c credential.helper=` (never saved to
  .git/config, ~/.git-credentials, or macOS Keychain).
- Guest clone directory is created with 0700 permissions and wiped on exit.
"""

from __future__ import annotations

import argparse
import getpass
import hashlib
import json
import os
import shutil
import stat
import subprocess
import sys
import tempfile
import time
from pathlib import Path

SERVER_KEY = "my-orchestrator"
DEFAULT_GUEST_DIR = Path("/tmp/my-orch-guest")
# Optional: fill in your own private repo URL once so you never have to type it on guest machines.
DEFAULT_REPO_URL = ""


def backup_path_for(mcp_path: Path) -> Path:
    digest = hashlib.sha256(str(mcp_path.resolve()).encode("utf-8")).hexdigest()[:10]
    return Path("/tmp") / f"orch-roam-backup-{digest}.json"


def copy_to_clipboard(text: str) -> bool:
    if shutil.which("pbcopy"):
        try:
            subprocess.run(["pbcopy"], input=text, text=True, check=True)
            return True
        except Exception:
            return False
    return False


def detect_workbuddy_app() -> str | None:
    if sys.platform != "darwin":
        return None
    for app_name in ("WorkBuddy", "WorkBuddy AI"):
        if Path(f"/Applications/{app_name}.app").is_dir():
            return app_name
    return None


def restart_workbuddy(app_name: str | None) -> bool:
    if not app_name or sys.platform != "darwin":
        return False
    try:
        subprocess.run(["osascript", "-e", f'tell application "{app_name}" to quit'], capture_output=True, timeout=10)
        time.sleep(2.0)
        subprocess.run(["open", "-a", app_name], capture_output=True, timeout=10, check=True)
        return True
    except Exception:
        return False


def open_folder_in_workbuddy(app_name: str | None, folder: Path) -> bool:
    if sys.platform != "darwin":
        return False
    try:
        if app_name:
            subprocess.run(["open", "-a", app_name, str(folder)], capture_output=True, timeout=10, check=True)
            return True
        subprocess.run(["open", str(folder)], capture_output=True, timeout=10, check=True)
        return True
    except Exception:
        return False


def run_git_with_token(git_args: list[str], token: str, cwd: Path | None = None) -> subprocess.CompletedProcess[str]:
    """Run git using an ephemeral 0700 GIT_ASKPASS script without touching Keychain or disk config."""
    fd, askpass_path = tempfile.mkstemp(prefix="orch-askpass-", suffix=".sh", dir="/tmp")
    try:
        os.chmod(askpass_path, stat.S_IRWXU)
        with os.fdopen(fd, "w", encoding="utf-8") as f:
            f.write(
                "#!/bin/sh\n"
                'case "$1" in\n'
                '  *Username*|*username*) printf "%s\\n" "x-access-token" ;;\n'
                '  *) printf "%s\\n" "$ORCH_EPHEMERAL_TOKEN" ;;\n'
                "esac\n"
            )
        env = os.environ.copy()
        env["GIT_ASKPASS"] = askpass_path
        env["GIT_TERMINAL_PROMPT"] = "0"
        env["ORCH_EPHEMERAL_TOKEN"] = token
        cmd = ["git", "-c", "credential.helper="]
        if cwd is not None:
            cmd.extend(["-C", str(cwd)])
        cmd.extend(git_args)
        return subprocess.run(cmd, env=env, capture_output=True, text=True)
    finally:
        try:
            os.unlink(askpass_path)
        except OSError:
            pass


def get_mounted_orch_dir(mcp_path: Path) -> Path | None:
    if not mcp_path.is_file():
        return None
    try:
        data = json.loads(mcp_path.read_text(encoding="utf-8"))
    except Exception:
        return None
    cfg = data.get("mcpServers", {}).get(SERVER_KEY)
    if not cfg:
        return None
    args = cfg.get("args") or []
    if args:
        script_path = Path(args[0]).expanduser()
        if script_path.name == "orchestrator_mcp.py":
            return script_path.parent.parent
    return DEFAULT_GUEST_DIR


def mount_mcp(mcp_path: Path, orch_dir: Path) -> Path:
    mcp_path.parent.mkdir(parents=True, exist_ok=True)
    bkp = backup_path_for(mcp_path)
    if mcp_path.is_file():
        if not bkp.exists():
            shutil.copy2(mcp_path, bkp)
        data = json.loads(mcp_path.read_text(encoding="utf-8"))
    else:
        data = {}

    servers = data.setdefault("mcpServers", {})
    servers[SERVER_KEY] = {
        "type": "stdio",
        "command": os.environ.get("ORCH_PYTHON_BIN") or sys.executable,
        "args": [str(orch_dir / "scripts" / "orchestrator_mcp.py")],
        "env": {
            "PATH": f"{Path.home() / '.local' / 'bin'}:/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin",
        },
    }
    tmp = mcp_path.with_suffix(".json.tmp")
    tmp.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
    tmp.replace(mcp_path)
    return bkp


def unmount_mcp(mcp_path: Path) -> bool:
    bkp = backup_path_for(mcp_path)
    removed = False
    if mcp_path.is_file():
        data = json.loads(mcp_path.read_text(encoding="utf-8"))
        servers = data.get("mcpServers", {})
        if SERVER_KEY in servers:
            del servers[SERVER_KEY]
            tmp = mcp_path.with_suffix(".json.tmp")
            tmp.write_text(json.dumps(data, indent=2, ensure_ascii=False) + "\n", encoding="utf-8")
            tmp.replace(mcp_path)
            removed = True
    if bkp.is_file():
        bkp.unlink()
    return removed


def step5_leave(
    mcp_path: Path,
    orch_dir: Path,
    in_memory_token: str | None = None,
    *,
    auto_push: bool | None = None,
    keep_dir: bool = False,
    no_restart: bool = False,
) -> int:
    print("\n================ [第 5 步：安全退场] ================")

    # Check if new memories were captured
    dirty = ""
    if (orch_dir / ".git").is_dir():
        st = subprocess.run(
            ["git", "-C", str(orch_dir), "status", "--porcelain", "memory/", "evolution/"],
            capture_output=True,
            text=True,
        )
        dirty = (st.stdout or "").strip()

    if dirty:
        print("检测到本次使用新沉淀了以下记忆：")
        print(dirty)
        should_push = auto_push
        if should_push is None:
            ans = input("是否把本次新学到的记忆推回你的云端仓库？[Y/n]: ").strip().lower()
            should_push = ans in ("", "y", "yes")

        if should_push:
            token = in_memory_token
            if not token:
                token = getpass.getpass("请再次输入专属 Token（隐藏输入，不落盘）以推送回云端: ").strip()
            if not token:
                print("[取消] 未输入 Token，跳过推送。为防丢失新记忆，暂不删除目录。", file=sys.stderr)
                return 1

            # Commit memory & evolution changes
            subprocess.run(["git", "-C", str(orch_dir), "add", "memory/", "evolution/"], check=False)
            commit_res = subprocess.run(
                ["git", "-C", str(orch_dir), "commit", "-m", "chore(memory): guest session sync"],
                capture_output=True,
                text=True,
            )
            if commit_res.returncode != 0 and "nothing to commit" not in (commit_res.stdout + commit_res.stderr):
                print(f"[ERROR] 本地提交失败：{commit_res.stderr.strip()}", file=sys.stderr)
                return 1

            # Pull rebase + push via ephemeral token
            pull_res = run_git_with_token(["pull", "--rebase", "origin", "HEAD"], token, cwd=orch_dir)
            if pull_res.returncode != 0:
                print(f"[ERROR] 拉取云端失败：{pull_res.stderr.strip()}", file=sys.stderr)
                return 1
            push_res = run_git_with_token(["push", "origin", "HEAD"], token, cwd=orch_dir)
            if push_res.returncode != 0:
                print(f"[ERROR] 推送云端失败：{push_res.stderr.strip()}", file=sys.stderr)
                return 1
            print("✅ 新记忆已安全同步回云端！")
    else:
        print("本次没有新的记忆变更，直接进入清理。")

    # Remove ONLY my-orchestrator from host mcp.json
    if unmount_mcp(mcp_path):
        print(f"✅ 已从 {mcp_path} 精准摘除 {SERVER_KEY}（对方原有配置完好无损）。")
    else:
        print(f"ℹ️  {mcp_path} 中未发现 {SERVER_KEY}。")

    # Wipe temporary guest folder (only if inside /tmp or /private/tmp)
    resolved = str(orch_dir.resolve()) if orch_dir.exists() else str(orch_dir)
    if (resolved.startswith("/tmp/") or resolved.startswith("/private/tmp/")) and not keep_dir:
        shutil.rmtree(orch_dir, ignore_errors=True)
        print(f"✅ 已彻底销毁临时目录：{orch_dir}（零文件、零 Token 残留）。")
    else:
        print(f"ℹ️  目录 {orch_dir} 非临时克隆目录，已保留不删除。")

    for extra_tmp in (Path("/tmp/orch-roam-launcher"), Path("/tmp/orch-uv")):
        if extra_tmp.exists():
            shutil.rmtree(extra_tmp, ignore_errors=True)

    if not no_restart:
        app_name = detect_workbuddy_app()
        if app_name and sys.stdin.isatty():
            ans = input(f"是否顺手重启 {app_name} 让卸载立刻生效？[Y/n]: ").strip().lower()
            if ans in ("", "y", "yes"):
                restart_workbuddy(app_name)

    print("=====================================================")
    print(" 🎉 无痕退场完成！对方电脑已恢复原状。")
    print("=====================================================")
    return 0


def run_entry_flow(args: argparse.Namespace, mcp_path: Path) -> int:
    guest_dir = Path(args.guest_dir)
    app_name = detect_workbuddy_app()
    token = ""

    # -------- STEP 1 --------
    print("\n================ [第 1 步：输入专属 Token 并无痕拉取] ================")
    if args.local_source:
        src = Path(args.local_source).expanduser().resolve()
        if guest_dir.exists():
            shutil.rmtree(guest_dir)
        shutil.copytree(src, guest_dir)
        os.chmod(guest_dir, stat.S_IRWXU)
        print(f"✅ 已从本地源复制到受保护临时目录（0700）：{guest_dir}")
    else:
        repo_url = args.repo or DEFAULT_REPO_URL
        if not repo_url:
            repo_url = input("请输入你的云端私有仓库地址 (如 https://github.com/你的名字/Orchestrator.git): ").strip()
        if not repo_url:
            print("[ERROR] 仓库地址不能为空。", file=sys.stderr)
            return 1

        token = getpass.getpass("请输入你的 GitHub 专属 Fine-Grained Token（输入时不显示，绝不落盘）: ").strip()
        if not token:
            print("[ERROR] Token 不能为空。", file=sys.stderr)
            return 1

        if guest_dir.exists():
            shutil.rmtree(guest_dir)
        guest_dir.mkdir(parents=True, mode=0o700)
        os.chmod(guest_dir, stat.S_IRWXU)

        print("正在通过一次性内存凭据拉取你的云端灵魂目录...")
        clone_res = run_git_with_token(["clone", "--depth", "1", repo_url, str(guest_dir)], token)
        if clone_res.returncode != 0:
            shutil.rmtree(guest_dir, ignore_errors=True)
            print(f"[ERROR] 拉取失败：{clone_res.stderr.strip()}", file=sys.stderr)
            return 1
        print(f"✅ 拉取成功（权限 0700，本地零 Token 残留）：{guest_dir}")

    mount_mcp(mcp_path, guest_dir)
    prompt_file = guest_dir / "core" / "GUEST_PROMPT.md"
    prompt_text = prompt_file.read_text(encoding="utf-8").strip() if prompt_file.is_file() else ""
    copied = copy_to_clipboard(prompt_text) if prompt_text else False
    print(f"✅ 已向 {mcp_path} 单独挂载 {SERVER_KEY}（未改动对方任何原有 MCP 或 CODEBUDDY.md）。")

    # -------- STEP 2 --------
    print("\n================ [第 2 步：重启 WorkBuddy] ================")
    if args.no_gui:
        print("ℹ️  已跳过 GUI 重启（--no-gui 模式）。")
    elif app_name:
        print(f"正在自动重启 {app_name}...")
        if restart_workbuddy(app_name):
            print(f"✅ {app_name} 已重启。")
        else:
            print(f"⚠️ 自动重启未成功，请手动完全退出并重新打开 {app_name}。")
    else:
        print("请手动完全退出并重新打开 WorkBuddy。")

    # -------- STEP 3 --------
    print("\n================ [第 3 步：在 WorkBuddy 中打开 MCP] ================")
    print("请在 WorkBuddy 界面按以下 3 步操作：")
    print("  1) 打开「设置 → 安全中心 → 工具管控」")
    print("  2) 找到 my-orchestrator 并点击「信任 / 开启」")
    if copied:
        print("  3) 新开一个空白对话，直接按 ⌘V 粘贴首句（已自动复制到剪贴板）")
    else:
        print("  3) 新开一个空白对话，复制粘贴以下首句：")
        print(prompt_text)

    # -------- STEP 4 --------
    print("\n================ [第 4 步：在 WorkBuddy 中显示 Orchestrator 文件夹] ================")
    if args.no_gui:
        print(f"ℹ️  已跳过打开文件夹（--no-gui 模式）。目录位置：{guest_dir}")
    else:
        if open_folder_in_workbuddy(app_name, guest_dir):
            print(f"✅ 已触发 {app_name or 'Finder'} 打开你的 Orchestrator 文件夹：{guest_dir}")
        else:
            print(f"请在 WorkBuddy 中手动「打开文件夹」选择：{guest_dir}")

    # -------- WAIT FOR STEP 5 --------
    if args.no_wait:
        print(f"\nℹ️  已挂起在后台。用完后再次运行本程序，将自动检测并直接进入第 5 步退场。")
        return 0

    print("\n-----------------------------------------------------")
    print(" 🚀 你现在可以放心使用你的专属 Orchestrator 了！")
    print(" 用完准备离开时，在这里输入 exit 并回车即可安全退场")
    print("（如果不小心关了此窗口，用完再运行一次本程序也会自动进入退场）")
    print("-----------------------------------------------------")
    while True:
        try:
            cmd = input("输入 exit 退场 > ").strip().lower()
        except (EOFError, KeyboardInterrupt):
            print("\n检测到终端退出信号，立即进入安全退场...")
            break
        if cmd in ("exit", "quit", "leave", "q", "退场"):
            break
        print("提示：输入 exit 并回车开始退场。")

    return step5_leave(mcp_path, guest_dir, in_memory_token=token or None, no_restart=args.no_gui)


def main() -> int:
    parser = argparse.ArgumentParser(
        prog="roam.py",
        description="Unified 5-step zero-residue roaming launcher (auto-detects mount vs leave).",
    )
    parser.add_argument("--repo", default="", help="Private Git repo URL (optional; prompted if omitted)")
    parser.add_argument("--workbuddy-dir", default="~/.workbuddy", help="WorkBuddy config dir")
    parser.add_argument("--guest-dir", default=str(DEFAULT_GUEST_DIR), help="Temporary guest folder path")
    parser.add_argument("--local-source", default="", help="Test/offline mode: copy from a local Orchestrator dir")
    parser.add_argument("--no-gui", action="store_true", help="Skip macOS GUI restart/open actions (for CI/testing)")
    parser.add_argument("--no-wait", action="store_true", help="Exit after Step 4 (run roam.py again later for Step 5)")
    parser.add_argument("--no-push", action="store_true", help="In Step 5, skip cloud push without prompting")
    parser.add_argument("--keep-dir", action="store_true", help="In Step 5, do not delete guest directory")
    args = parser.parse_args()

    mcp_path = Path(os.path.expanduser(args.workbuddy_dir)) / "mcp.json"
    mounted_dir = get_mounted_orch_dir(mcp_path)

    if mounted_dir is not None:
        print(f"🔍 检测到本机已挂载 {SERVER_KEY}（目录：{mounted_dir}），直接进入第 5 步退场流程！")
        return step5_leave(
            mcp_path,
            mounted_dir,
            auto_push=False if args.no_push else None,
            keep_dir=args.keep_dir,
            no_restart=args.no_gui,
        )

    print(f"🔍 检测到本机尚未挂载 {SERVER_KEY}，进入第 1 步进场流程！")
    return run_entry_flow(args, mcp_path)


if __name__ == "__main__":
    sys.exit(main())
