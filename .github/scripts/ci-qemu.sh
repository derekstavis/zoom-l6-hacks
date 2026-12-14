#!/usr/bin/env bash
set -euo pipefail

stage=emulator/qemu/build-source

configure_toolchain() {
  case "$RUNNER_OS" in
    macOS)
      local python_prefix
      python_prefix=$(brew --prefix python@3.14)
      export PYTHON="$python_prefix/bin/python3.14"
      ;;
    Linux)
      export CC=clang-21 CXX=clang++-21 LLD=/usr/bin/ld.lld-21
      ;;
    *) printf 'Unsupported QEMU runner: %s\n' "$RUNNER_OS" >&2; return 1 ;;
  esac
}

cache_inputs() {
  local profile
  case "$RUNNER_OS" in
    macOS) profile=macos-arm64 ;;
    Linux) profile=linux-x86_64 ;;
  esac
  # Meson and Python record absolute paths in the configured build.
  printf '%s\n' "$(pwd -P)" "$RUNNER_OS" "$RUNNER_ARCH" "${ImageVersion:-}" \
    "${MACOSX_DEPLOYMENT_TARGET:-}" "${SDKROOT:-}" "${AR:-}" "${CFLAGS:-}" "${LDFLAGS:-}"
  git rev-parse HEAD:emulator/qemu/upstream HEAD:emulator/qemu/patches \
    "HEAD:emulator/qemu/pgo/$profile.profdata.gz" HEAD:tools/qemu-build HEAD:.cargo/config.toml
  git hash-object .github/scripts/ci-qemu.sh
  # Board content may change on a partial restore. Adding or removing a
  # staged file requires a freshly configured tree.
  git ls-tree -r --name-only HEAD emulator/qemu/hw
  ninja --version
  case "$RUNNER_OS" in
    macOS)
      xcodebuild -version
      xcrun --sdk macosx --show-sdk-path
      xcrun --sdk macosx --show-sdk-version
      sw_vers
      /opt/homebrew/opt/llvm@21/bin/clang --version
      /opt/homebrew/opt/lld@21/bin/ld64.lld --version
      "$PYTHON" --version
      brew list --formula --versions | LC_ALL=C sort
      ;;
    Linux)
      "$CC" --version
      "$LLD" --version
      dpkg-query -W -f='${binary:Package} ${Version}\n' | LC_ALL=C sort
      ;;
  esac
}

cache_key() {
  configure_toolchain
  local fingerprint board
  fingerprint=$(
    set -e
    cache_inputs | git hash-object --stdin
  )
  board=$(git rev-parse HEAD:emulator/qemu/hw)
  printf 'prefix=qemu-ninja-v2-%s-%s-%s-\nkey=qemu-ninja-v2-%s-%s-%s-%s\narchive=%s/qemu-build.pax\n' \
    "$RUNNER_OS" "$RUNNER_ARCH" "$fingerprint" "$RUNNER_OS" "$RUNNER_ARCH" "$fingerprint" "$board" "$RUNNER_TEMP"
}

build() {
  configure_toolchain
  if [[ -n ${QEMU_CACHE_ARCHIVE:-} && -f "$QEMU_CACHE_ARCHIVE" ]]; then
    if tar -xf "$QEMU_CACHE_ARCHIVE" -C emulator/qemu &&
       cargo run --locked -p qemu-build -- --reuse-ci-build &&
       "$stage/build/qemu-system-arm" -machine help | grep '^l6max-main ' >/dev/null; then
      return
    fi
    printf '::warning::Could not resume the cached QEMU build; configuring a clean tree.\n'
    rm -rf -- "$stage"
  fi
  cargo run --locked -p qemu-build -- --minimal --optimized
}

case "${1:-}" in
  key) cache_key ;;
  build) build ;;
  archive)
    # PAX retains the precise timestamps compared against Ninja's logs, along
    # with the staged sources, virtualenv, dependency data, and object files.
    tar --format pax -cf "${QEMU_CACHE_ARCHIVE:?}" -C emulator/qemu build-source
    ;;
  *) printf 'Usage: %s {key|build|archive}\n' "$0" >&2; exit 2 ;;
esac
