#!/usr/bin/env bash
set -euo pipefail

# Zero-dependency launcher for Personal Agent Orchestrator roaming mode.
# Automatically finds Python 3 -> existing `uv` -> ephemeral `/tmp/orch-uv` (cleaned on exit).
# Safe to host in a public GitHub repo (contains zero personal data or credentials).

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" 2>/dev/null && pwd || echo "/tmp")"
ROAM_PY="$SCRIPT_DIR/roam.py"
RAW_BASE="https://raw.githubusercontent.com/Qiuses/orch-roam/main"

# If executed via `curl ... | bash`, download roam.py into /tmp/orch-roam-launcher/
if [[ ! -f "$ROAM_PY" ]]; then
  LAUNCHER_DIR="/tmp/orch-roam-launcher"
  mkdir -p "$LAUNCHER_DIR"
  chmod 700 "$LAUNCHER_DIR"
  ROAM_PY="$LAUNCHER_DIR/roam.py"
  curl -fsSL "$RAW_BASE/roam.py" -o "$ROAM_PY"
fi

# 1. Try system python3 (>= 3.10)
if command -v python3 >/dev/null 2>&1; then
  if python3 -c 'import sys; raise SystemExit(0 if sys.version_info >= (3, 10) else 1)' 2>/dev/null; then
    export ORCH_PYTHON_BIN="$(command -v python3)"
    exec "$ORCH_PYTHON_BIN" "$ROAM_PY" "$@"
  fi
fi

# 2. Try existing `uv`
UV_BIN=""
if command -v uv >/dev/null 2>&1; then
  UV_BIN="$(command -v uv)"
elif [[ -x "/tmp/orch-uv/bin/uv" ]]; then
  UV_BIN="/tmp/orch-uv/bin/uv"
fi

# 3. Offer ephemeral portable `uv` in /tmp/orch-uv (zero host pollution, wiped on leave)
if [[ -z "$UV_BIN" ]]; then
  echo "[roam] 当前电脑未检测到 Python 3.10+。"
  printf "是否在 /tmp/orch-uv 下载临时便携版 uv + Python（退场时自动彻底删除，不污染系统）？[Y/n]: "
  read -r ans </dev/tty || ans="y"
  case "${ans:-y}" in
    y|Y|yes|YES)
      mkdir -p /tmp/orch-uv/bin
      chmod 700 /tmp/orch-uv
      UV_INSTALL_DIR="/tmp/orch-uv/bin" curl -LsSf https://astral.sh/uv/install.sh | env UV_NO_MODIFY_PATH=1 UV_INSTALL_DIR="/tmp/orch-uv/bin" sh >/dev/null
      UV_BIN="/tmp/orch-uv/bin/uv"
      ;;
    *)
      echo "[roam] 已取消。请先安装 Python 3.10+ 后重试。" >&2
      exit 1
      ;;
  esac
fi

PY_PATH="$("$UV_BIN" python find 3.12 2>/dev/null || true)"
if [[ -z "$PY_PATH" ]]; then
  echo "[roam] 正在通过 uv 获取便携 Python 3.12..."
  "$UV_BIN" python install 3.12 >/dev/null
  PY_PATH="$("$UV_BIN" python find 3.12)"
fi

export ORCH_PYTHON_BIN="$PY_PATH"
exec "$PY_PATH" "$ROAM_PY" "$@"
