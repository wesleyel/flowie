#!/usr/bin/env bash
# Run only on a clean CI runner; no package submission or publication.
set -euo pipefail
script_dir="$(cd -- "$(dirname -- "${BASH_SOURCE[0]}")" && pwd)"
: "${RUNNER_TEMP:?RUNNER_TEMP is required}" "${VERSION:?VERSION is required}" "${CHANNEL:?CHANNEL is required}"
python3 -B "$script_dir/distribution.py" context "$RUNNER_TEMP/distribution/report.json" --version "$VERSION" --channel "$CHANNEL"
report="$RUNNER_TEMP/distribution/report.json"
downloads="$RUNNER_TEMP/downloads"
mkdir "$downloads"
prefix="Flowie-$VERSION-linux-x86_64"
gh release download "v$VERSION" --repo wesleyel/flowie --dir "$downloads" \
  --pattern "$prefix.tar.gz" --pattern "$prefix.AppImage"
for file in "$downloads/$prefix.tar.gz" "$downloads/$prefix.AppImage"; do
  python3 -B "$script_dir/distribution.py" verify-file "$report" "$file"
done
# The exact tarball passed strict path and member checks in prepare.
srcdir="$RUNNER_TEMP/flowie-source"
mkdir "$srcdir"
tar --no-same-owner -xzf "$downloads/$prefix.tar.gz" -C "$srcdir"
python3 -B "$script_dir/distribution.py" smoke "$srcdir/$prefix/bin/flowie"
chmod +x "$downloads/$prefix.AppImage"
APPIMAGE_EXTRACT_AND_RUN=1 python3 -B "$script_dir/distribution.py" smoke "$downloads/$prefix.AppImage"
if [[ "$CHANNEL" == stable ]]; then
  pkgbuild="$RUNNER_TEMP/distribution/staged/aur/PKGBUILD"
  bash -n "$pkgbuild"
  pkgdir="$RUNNER_TEMP/flowie-pkg"
  # This only proves the package function/layout; Arch dependency resolution,
  # makepkg, pacman and actual submission remain a separate staged task.
  bash -eu -c 'source "$1"; srcdir="$2"; pkgdir="$3"; package' _ "$pkgbuild" "$srcdir" "$pkgdir"
  test -f "$pkgdir/usr/bin/flowie.package-managed"
  cmp "$srcdir/$prefix/bin/flowie" "$pkgdir/usr/bin/flowie"
  test -f "$pkgdir/usr/share/applications/flowie.spokey.cn.desktop"
  python3 -B "$script_dir/distribution.py" smoke "$pkgdir/usr/bin/flowie"
fi
