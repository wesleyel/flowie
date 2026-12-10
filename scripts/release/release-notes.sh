#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../.."

section() {
  local version=$1 changelog=${2:-CHANGELOG.md}
  local notes
  notes=$(awk -v v="$version" '
    /^## \[/ { if (found) exit; if (index($0, "## [" v "]") == 1) { found = 1; next } }
    /^\[[^]]+\]: / { next }
    found { print }
  ' "$changelog" | sed -e '/./,$!d')
  if [ -z "$(printf '%s' "$notes" | tr -d '[:space:]')" ]; then
    echo "$changelog has no entry for $version" >&2
    return 1
  fi
  printf '%s\n' "$notes"
}

marketing=$(sed -nE '/^\[workspace.package\]/,/^\[/ s/^version = "(.*)"/\1/p' Cargo.toml)
version=${1:?Expected --version, --check or a release version}

case "$version" in
  --version)
    printf '%s\n' "$marketing"
    exit
    ;;
  --check)
    version=$marketing
    if ! section "$version" CHANGELOG.md > /dev/null 2>&1; then
      version=$(awk -v prefix="## [${marketing}-rc." 'index($0, prefix) == 1 { split($0, parts, /[\[\]]/); print parts[2]; exit }' CHANGELOG.md)
    fi
    ;;
esac

if ! [[ $version =~ ^[0-9]+\.[0-9]+\.[0-9]+(-rc\.[0-9]+)?$ && ${version%%-*} == "$marketing" ]]; then
  echo "Expected changelog notes matching Cargo.toml ($marketing); got '$version'" >&2
  exit 1
fi
english=$(section "$version" CHANGELOG.md)
chinese=$(section "$version" CHANGELOG.zh-CN.md)
if [[ ${1:-} == --check ]]; then exit 0; fi

printf '%s\n\n---\n\n## 中文更新日志\n\n%s\n' "$english" "$chinese"
if [[ ${2:-} == --github ]]; then
  base="https://github.com/${GITHUB_REPOSITORY:-wesleyel/flowie}/releases/download/v$version"
  # One row per package: the file links to its download; checksums live in SHA256SUMS.txt.
  row() {
    local platform=$1 file="Flowie-$version-$2" extra=${3:-}
    printf '| %s | [%s](%s/%s)%s |\n' "$platform" "$file" "$base" "$file" "$extra"
  }
  printf '\n## Downloads / 下载\n\n| Platform / 平台 | Download / 下载 |\n|---|---|\n'
  row "macOS 13+ (Apple silicon)" macos-arm64.dmg " · [Mac App Store](https://apps.apple.com/app/id6835913837)"
  row "macOS 13+ (Intel)" macos-x64.dmg
  row "Windows 10/11 x64 (preview / 预览)" windows-x64.zip
  row "Linux x86_64, AppImage (preview / 预览; glibc 2.35+)" linux-x86_64.AppImage
  row "Linux x86_64, tar.gz (preview / 预览; glibc 2.35+)" linux-x86_64.tar.gz
  printf '\n[Checksums / 校验文件 (SHA256SUMS.txt)](%s/SHA256SUMS.txt) · [Installation and upgrading from a release candidate / 安装与候选版升级说明](https://flowie.org/download/) · [All versions / 全部版本](https://flowie.org/download/#versions)\n' "$base"
fi
