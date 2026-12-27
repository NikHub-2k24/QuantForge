#!/usr/bin/env bash
# Export exactly one clean, committed source tree without local build products.
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"
if [[ -n $(git status --porcelain) ]]; then
  echo 'Commit or set aside pending work before packaging.' >&2
  exit 1
fi
revision=$(git rev-parse HEAD)
name="quantforge-${revision:0:12}"
mkdir -p dist
git archive --format=tar --prefix="$name/" "$revision" | gzip -n > "dist/$name.tar.gz"
(
  cd dist
  sha256sum "$name.tar.gz" > "$name.tar.gz.sha256"
  sha256sum -c "$name.tar.gz.sha256"
  test "$(gzip -dc "$name.tar.gz" | { git get-tar-commit-id; cat >/dev/null; })" = "$revision"
)
