#!/usr/bin/env bash
set -euo pipefail

# Keep the existing full-build fallback for releases, manual runs, and missing diffs.
diff_base() {
  [[ ${CI_RELEASE_BUILD:-false} != true ]] || return 1
  case "${GITHUB_EVENT_NAME:-}" in
    pull_request)
      # The checked-out PR merge commit is compared with its base-side parent.
      git rev-parse --verify HEAD^2 >/dev/null 2>&1 || return 1
      printf 'HEAD^1\n'
      ;;
    push)
      [[ ${GITHUB_REF:-} == refs/heads/main &&
         ${CI_BEFORE:-} =~ ^[0-9a-f]{40}$ &&
         $CI_BEFORE != 0000000000000000000000000000000000000000 ]] || return 1
      if ! git cat-file -e "$CI_BEFORE^{commit}" 2>/dev/null; then
        git fetch --no-tags --depth=1 origin "$CI_BEFORE" >&2 || return 1
      fi
      printf '%s\n' "$CI_BEFORE"
      ;;
    *) return 1 ;;
  esac
}

classify() {
  local path
  while IFS= read -r -d '' path; do
    case "$path" in
      # Both packagers copy the project's licenses into their bundles.
      LICENSE|NOTICE.md|emulator/qemu/COPYING)
        macos=true macos_bundle=true linux_appimage=true ;;
      web/public/loadable-patches/accounting.json)
        linux=true ;;
      # The host embeds the published SD modules and the workspace checks them.
      web/public/loadable-patches/*)
        macos=true macos_bundle=true linux=true linux_appimage=true ;;
      .github/workflows/web.yml|web/*|*.md|docs/images/*.png|docs/images/*.svg)
        ;;
      tools/macos-package/*)
        macos=true macos_bundle=true linux=true ;;
      emulator/qemu/pgo/macos-arm64.*)
        macos=true macos_bundle=true ;;
      tools/linux-package/*|emulator/qemu/pgo/linux-x86_64.*)
        linux=true linux_appimage=true ;;
      emulator/qemu/tests/*)
        linux_appimage=true ;;
      # l6dbg has a native MIDI backend and l6test exercises APFS.
      tools/l6dbg/*|tools/l6test/*)
        macos=true linux=true ;;
      tests/*|tools/cpu-profile/*|tools/l6fs/*|tools/qemu-run/*)
        linux=true ;;
      *)
        # Shared and unfamiliar paths keep the complete native checks.
        macos=true macos_bundle=true linux=true linux_appimage=true ;;
    esac
  done
}

macos=true macos_bundle=true linux=true linux_appimage=true
changed=$(mktemp)
trap 'rm -f "$changed"' EXIT
# Treat renames as a deletion and addition so both paths affect job selection.
if base=$(diff_base) &&
   git diff --name-only -z --no-renames --ignore-submodules=none "$base" HEAD -- > "$changed" &&
   [[ -s "$changed" ]]; then
  macos=false macos_bundle=false linux=false linux_appimage=false
  classify < "$changed"
fi

printf 'macos=%s\nmacos_bundle=%s\nlinux=%s\nlinux_appimage=%s\n' \
  "$macos" "$macos_bundle" "$linux" "$linux_appimage"
