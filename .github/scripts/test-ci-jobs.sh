#!/usr/bin/env bash
set -euo pipefail

script="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)/ci-jobs.sh"
fixture=$(mktemp -d)
trap 'rm -rf "$fixture"' EXIT
cd "$fixture"
git init -q -b main
git config user.name 'CI job selection'
git config user.email 'ci@example.invalid'
git config commit.gpgsign false

commit_paths() {
  local path
  for path; do
    mkdir -p -- "$(dirname -- "$path")"
    printf 'fixture\n' >> "$path"
  done
  git add -A
  git commit -qm 'Change fixture paths'
}

expect_jobs() {
  local expected=$1 actual
  shift
  actual=$(env "$@" bash "$script" | cut -d= -f2 | paste -sd ' ' -)
  if [[ $actual != "$expected" ]]; then
    printf 'Expected jobs: %s\nActual jobs:   %s\nInputs: %s\n' "$expected" "$actual" "$*" >&2
    exit 1
  fi
}

check_push() {
  local expected=$1 before
  shift
  before=$(git rev-parse HEAD)
  commit_paths "$@"
  expect_jobs "$expected" GITHUB_EVENT_NAME=push GITHUB_REF=refs/heads/main CI_BEFORE="$before"
}

commit_paths README.md
export CI_RELEASE_BUILD=false
check_push 'false false false false' README.md 'docs/images/board diagram.png'
check_push 'false false false false' web/src/App.tsx .github/workflows/web.yml
check_push 'true true false true' NOTICE.md
check_push 'false false true false' web/public/loadable-patches/accounting.json
check_push 'true true true true' web/public/loadable-patches/L6max/patch.bin
check_push 'true true true false' tools/macos-package/src/main.rs
check_push 'true true false false' emulator/qemu/pgo/macos-arm64.profdata.gz
check_push 'false false true true' emulator/qemu/pgo/linux-x86_64.profdata.gz
check_push 'false false false true' emulator/qemu/tests/panel-qtest.py
check_push 'true false true false' tools/l6test/src/cache.rs
check_push 'true false true false' tools/l6dbg/src/midi.rs
check_push 'false false true false' tools/qemu-run/src/main.rs tests/emulator/cases/boot/test.toml
check_push 'true true true true' docs/guides/install/models.json
check_push 'true true true true' emulator/host/src/lib.rs web/README.md
check_push 'true true true true' new-component/source.rs

# A release and a manually dispatched run build everything, even after a docs change.
before=$(git rev-parse HEAD)
commit_paths README.md
expect_jobs 'true true true true' GITHUB_EVENT_NAME=push GITHUB_REF=refs/heads/main CI_BEFORE="$before" CI_RELEASE_BUILD=true
expect_jobs 'true true true true' GITHUB_EVENT_NAME=workflow_dispatch
expect_jobs 'true true true true' GITHUB_EVENT_NAME=push GITHUB_REF=refs/heads/main CI_BEFORE="$(git rev-parse HEAD)"
expect_jobs 'true true true true' GITHUB_EVENT_NAME=pull_request

# The PR merge diff excludes changes made only on main. Both sides of a rename
# still count, even when the new path is a docs file.
git switch -qc topic
commit_paths docs/project.md
git switch -q main
commit_paths emulator/host/src/lib.rs
git merge -q --no-ff -m 'Merge docs fixture' topic
expect_jobs 'false false false false' GITHUB_EVENT_NAME=pull_request
git switch -qc rename
git mv emulator/host/src/lib.rs docs/former-source.md
git commit -qm 'Rename shared source'
git switch -q main
git merge -q --no-ff -m 'Merge rename fixture' rename
expect_jobs 'true true true true' GITHUB_EVENT_NAME=pull_request

printf 'CI job selection checks passed.\n'
