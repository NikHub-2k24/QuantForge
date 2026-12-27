#!/usr/bin/env bash
set -euo pipefail

# Reusable, idempotent environment setup script for QuantForge remote sessions.
# Usage: scripts/setup.sh [--core-only] [--check-network]

CORE_ONLY=false
CHECK_NETWORK=false
for arg in "$@"; do
  case "$arg" in
    --core-only) CORE_ONLY=true ;;
    --check-network) CHECK_NETWORK=true ;;
    -h|--help)
      echo "Usage: $0 [--check-network]"
      exit 0
      ;;
    *)
      echo "Unknown option: $arg" >&2
      exit 1
      ;;
  esac
done

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/.." && pwd)"
CARGO_JOBS=2
export CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}"
export RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}"

echo "==> [1/4] Checking required Debian/Ubuntu system packages"
APT_PACKAGES=(
  build-essential
  gcc
  g++
  python3
  git
  curl
  ca-certificates
)

if [ "$CORE_ONLY" = false ]; then
  APT_PACKAGES+=(python3-dev cmake pkg-config libssl-dev)
fi
MISSING_PACKAGES=()
for pkg in "${APT_PACKAGES[@]}"; do
  if ! dpkg-query -W -f='${Status}' "$pkg" 2>/dev/null | grep -q "install ok installed"; then
    MISSING_PACKAGES+=("$pkg")
  fi
done

if [ "${#MISSING_PACKAGES[@]}" -gt 0 ]; then
if [ "$(id -u)" -eq 0 ]; then
  SUDO=""
elif command -v sudo >/dev/null 2>&1; then
  SUDO="sudo"
else
  echo "Error: root privileges or sudo are required to install missing system packages." >&2
  exit 1
fi

  echo "Installing missing packages: ${MISSING_PACKAGES[*]}"
  $SUDO env DEBIAN_FRONTEND=noninteractive apt-get update -qq
  $SUDO env DEBIAN_FRONTEND=noninteractive apt-get install -y -qq "${MISSING_PACKAGES[@]}"
else
  echo "All required system packages are already installed."
fi

echo "==> [2/4] Ensuring Rust stable toolchain and Cargo"
if ! command -v rustup >/dev/null 2>&1; then
  if [ -f "$CARGO_HOME/env" ]; then
    # shellcheck disable=SC1090
    source "$CARGO_HOME/env"
  fi
fi

if ! command -v rustup >/dev/null 2>&1; then
  echo "Installing Rust stable via rustup..."
  curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh -s -- -y --default-toolchain stable --profile default
  # shellcheck disable=SC1090
  source "$CARGO_HOME/env"
fi

if ! rustup toolchain list | grep -q '^stable'; then
  rustup toolchain install stable --profile default
fi
if ! rustup show active-toolchain 2>/dev/null | grep -q '^stable'; then
  rustup default stable >/dev/null
fi

# Ensure Cargo bin directory is on PATH for non-interactive shells if needed.
if ! echo ":$PATH:" | grep -q ":$CARGO_HOME/bin:"; then
  export PATH="$CARGO_HOME/bin:$PATH"
  if [ -f "$HOME/.bashrc" ] && [ -w "$HOME/.bashrc" ]; then
    EXPORT_LINE="export PATH=\"$CARGO_HOME/bin:\$PATH\""
    grep -qxF "$EXPORT_LINE" "$HOME/.bashrc" || echo "$EXPORT_LINE" >> "$HOME/.bashrc"
  fi
fi

echo "==> [3/4] Configuring Cargo parallel build jobs (jobs = $CARGO_JOBS)"
mkdir -p "$CARGO_HOME"
CARGO_CONFIG="$CARGO_HOME/config.toml"
python3 - "$CARGO_CONFIG" "$CARGO_JOBS" <<'PY'
import pathlib
import re
import sys

config_path = pathlib.Path(sys.argv[1])
jobs = sys.argv[2]
content = config_path.read_text(encoding="utf-8") if config_path.exists() else ""

# Match an existing [build] section header and its body up to the next section header.
section_re = re.compile(r"(?ms)^(\[build\]\s*(?:\n|\Z))(.*?)(?=^\[|\Z)")
match = section_re.search(content)

if match:
    header, body = match.group(1), match.group(2)
    jobs_re = re.compile(r"(?m)^jobs\s*=\s*\S+.*$")
    if jobs_re.search(body):
        new_body = jobs_re.sub(f"jobs = {jobs}", body, count=1)
    else:
        header = header if header.endswith("\n") else f"{header}\n"
        sep = "" if (not body or body.endswith("\n")) else "\n"
        new_body = f"{body}{sep}jobs = {jobs}\n"
    updated = content[: match.start()] + header + new_body + content[match.end() :]
else:
    sep = "" if not content else ("\n" if content.endswith("\n") else "\n\n")
    updated = f"{content}{sep}# Cap parallel Cargo compilation jobs to reduce peak memory usage.\n[build]\njobs = {jobs}\n"

if updated != content:
    config_path.write_text(updated, encoding="utf-8")
    print(f"Updated {config_path} (build.jobs = {jobs})")
else:
    print(f"{config_path} already configured (build.jobs = {jobs})")
PY

# Keep the repo-local Cargo config present if running outside a full checkout.
if [ -d "$REPO_ROOT" ] && [ ! -f "$REPO_ROOT/.cargo/config.toml" ]; then
  mkdir -p "$REPO_ROOT/.cargo"
  cat > "$REPO_ROOT/.cargo/config.toml" <<EOF
# Cap parallel Cargo compilation jobs to reduce peak memory usage in remote sessions.
[build]
jobs = $CARGO_JOBS
EOF
  echo "Created $REPO_ROOT/.cargo/config.toml"
fi

echo "==> [4/4] Verifying installed toolchain"
echo "rustc:      $(rustc --version)"
echo "cargo:      $(cargo --version)"
echo "rustup:     $(rustup --version 2>/dev/null | head -n 1)"
echo "gcc:        $(gcc --version | head -n 1)"
echo "g++:        $(g++ --version | head -n 1)"
echo "python3:    $(python3 --version) ($(command -v python3))"
PYTHON_INC="$(python3 -c "import sysconfig; print(sysconfig.get_path('include'))")"
echo "Python.h:   $PYTHON_INC/Python.h ($([ -f "$PYTHON_INC/Python.h" ] && echo ok || echo MISSING))"
echo "sys Python: /usr/include/python3.12/Python.h ($([ -f /usr/include/python3.12/Python.h ] && echo ok || echo MISSING))"
if [ "$CORE_ONLY" = false ]; then
echo "cmake:      $(cmake --version | head -n 1)"
echo "pkg-config: $(pkg-config --version)"
echo "openssl:    $(pkg-config --modversion openssl)"
fi
echo "git:        $(git --version)"
CARGO_JOBS_ACTIVE="$(python3 - "$REPO_ROOT/.cargo/config.toml" "$CARGO_CONFIG" <<'PY'
import pathlib, sys, tomllib
results = []
for p in sys.argv[1:]:
    path = pathlib.Path(p)
    if path.exists():
        data = tomllib.loads(path.read_text(encoding="utf-8"))
        val = data.get("build", {}).get("jobs")
        if val is not None:
            results.append(f"{val} ({path})")
print(", ".join(results) if results else "unset")
PY
)"
echo "cargo jobs: $CARGO_JOBS_ACTIVE"

if [ "$CHECK_NETWORK" = true ]; then
  echo "==> Checking network connectivity"
  curl -sf -o /dev/null --max-time 15 https://index.crates.io/config.json && echo "index.crates.io: ok"
  curl -sf -A "QuantForge-setup/0.1" -o /dev/null --max-time 15 https://crates.io/api/v1/crates/serde && echo "crates.io API: ok"
  curl -sf -o /dev/null --max-time 15 https://pypi.org/simple/pip/ && echo "pypi.org: ok"
  curl -sf -o /dev/null --max-time 15 https://api.kraken.com/0/public/Time && echo "api.kraken.com: ok"
  python3 - <<'PY'
import base64, os, socket, ssl

host, path = "ws.kraken.com", "/v2"
key = base64.b64encode(os.urandom(16)).decode("ascii")
req = (
    f"GET {path} HTTP/1.1\r\n"
    f"Host: {host}\r\n"
    f"Upgrade: websocket\r\n"
    f"Connection: Upgrade\r\n"
    f"Sec-WebSocket-Key: {key}\r\n"
    f"Sec-WebSocket-Version: 13\r\n\r\n"
).encode("ascii")
ctx = ssl.create_default_context()
with socket.create_connection((host, 443), timeout=15) as raw:
    with ctx.wrap_socket(raw, server_hostname=host) as tls:
        tls.sendall(req)
        status = tls.recv(4096).decode("latin1").splitlines()[0]
        if "101" not in status:
            raise RuntimeError(f"Unexpected WebSocket handshake response: {status}")
        tls.sendall(bytes([0x88, 0x80]) + os.urandom(4))
        print(f"wss://{host}{path}: ok ({status})")
PY
fi

echo "==> QuantForge environment setup complete."
