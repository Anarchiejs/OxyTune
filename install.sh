#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")"

if [ "$(uname -s)" = "Darwin" ] && command -v xcode-select >/dev/null 2>&1; then
  if ! xcode-select -p >/dev/null 2>&1; then
    echo "Installing the Xcode Command Line Tools first..."
    xcode-select --install || true
    until xcode-select -p >/dev/null 2>&1; do
      sleep 5
    done
  fi
fi

if command -v python3 >/dev/null 2>&1 && python3 -c 'import sys; raise SystemExit(0 if sys.version_info >= (3, 9) else 1)' >/dev/null 2>&1; then
  exec python3 install.py "$@"
fi

if command -v python >/dev/null 2>&1 && python -c 'import sys; raise SystemExit(0 if sys.version_info >= (3, 9) else 1)' >/dev/null 2>&1; then
  exec python install.py "$@"
fi

echo "Python 3.9 or newer is required. Install Python 3 and run this script again." >&2
exit 1
