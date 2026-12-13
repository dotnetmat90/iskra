#!/usr/bin/env bash
# Draft a GitHub release of the Iskra live images. DRAFT ONLY: there is no publish path here.
# Publishing the draft is the maintainer's own step, on github.com.
#
#   tools/release.sh --draft --version v0.1.0 [options]
#
# Per architecture, give either the finished live image (--arm64-live / --x86_64-live) or a base
# (--arm64-tar / --x86_64-tar: the Arch tarball; the system image and the live image are built).
# --arm64-img / --x86_64-img take an already built system image (skips build-image.sh).
#
# Options:
#   --out DIR        where the .zst files and SHA256SUMS go (default ~/scratch/release-VERSION;
#                    must be outside the repository: images are never committed)
#   --notes FILE     release notes (default: a short generated file in DIR)
#   --repo OWNER/REPO  passed to gh as --repo
#   --dry-run        print every command; run only zstd and sha256sum on live images you gave
#                    (builds and gh never run)
set -euo pipefail

HERE=$(cd "$(dirname "$0")/.." && pwd)
DRAFT=0 DRY=0 VERSION="" OUT="" NOTES="" REPO=""
declare -A LIVE IMG TAR
while [ $# -gt 0 ]; do
  case $1 in
    --draft) DRAFT=1 ;;
    --dry-run) DRY=1 ;;
    --version) VERSION=$2; shift ;;
    --out) OUT=$2; shift ;;
    --notes) NOTES=$2; shift ;;
    --repo) REPO=$2; shift ;;
    --arm64-live) LIVE[arm64]=$2; shift ;;
    --x86_64-live) LIVE[x86_64]=$2; shift ;;
    --arm64-img) IMG[arm64]=$2; shift ;;
    --x86_64-img) IMG[x86_64]=$2; shift ;;
    --arm64-tar) TAR[arm64]=$2; shift ;;
    --x86_64-tar) TAR[x86_64]=$2; shift ;;
    *) echo "release.sh: unknown option $1 (there is no publish option; drafts only)" >&2; exit 2 ;;
  esac
  shift
done

[ "$DRAFT" = 1 ] || { echo "release.sh: refusing to run without --draft. This script only makes draft releases." >&2; exit 2; }
[[ $VERSION =~ ^v[0-9]+\.[0-9]+\.[0-9]+([-.][0-9A-Za-z.]+)?$ ]] || { echo "release.sh: --version vX.Y.Z is required" >&2; exit 2; }
OUT=${OUT:-$HOME/scratch/release-$VERSION}
case $(realpath -m "$OUT")/ in "$HERE"/*) echo "release.sh: --out must be outside the repository ($HERE): images are never committed" >&2; exit 2 ;; esac
mkdir -p "$OUT"
OUT=$(cd "$OUT" && pwd)

# run: print the command (quoted); run it unless this is a dry run
run() { printf '+'; printf ' %q' "$@"; printf '\n'; [ "$DRY" = 1 ] || "$@"; }

FILES=()
for arch in arm64 x86_64; do
  live=${LIVE[$arch]:-}
  if [ -z "$live" ] && { [ -n "${IMG[$arch]:-}" ] || [ -n "${TAR[$arch]:-}" ]; }; then
    img=${IMG[$arch]:-}
    if [ -z "$img" ]; then
      img=$OUT/iskra-$arch.img
      script=$HERE/linux/build-image.sh
      [ "$arch" = x86_64 ] && script=$HERE/linux/x86_64/build-image.sh
      run sudo bash "$script" "${TAR[$arch]}" "$img"
    fi
    live=$OUT/iskra-live-$arch.img
    run sudo "$HERE/linux/build-live.sh" "$img" "$live"
  fi
  [ -n "$live" ] || continue
  zst=$OUT/iskra-live-$arch.img.zst
  if [ "$DRY" = 1 ] && [ ! -f "$live" ]; then
    printf '+ zstd -19 -T0 -f %s -o %s\n' "$live" "$zst"   # live image not built in a dry run
    FILES+=("$zst"); continue
  fi
  # zstd only reads and writes under --out, so it runs in a dry run too
  printf '+ zstd -19 -T0 -f %q -o %q\n' "$live" "$zst"; zstd -q -19 -T0 -f "$live" -o "$zst"
  FILES+=("$zst")
done
[ ${#FILES[@]} -gt 0 ] || { echo "release.sh: no images given (see the header of this script)" >&2; exit 2; }

# SHA256SUMS lists bare file names, so `sha256sum -c SHA256SUMS` works in the download folder.
# (in a dry run, files that were not built are left out of SHA256SUMS)
SUMMED=(); for f in "${FILES[@]}"; do [ -f "$f" ] && SUMMED+=("${f##*/}"); done
if [ ${#SUMMED[@]} -gt 0 ]; then
  (cd "$OUT" && sha256sum "${SUMMED[@]}" > SHA256SUMS)
  echo "+ wrote $OUT/SHA256SUMS"
else
  echo "+ (cd $OUT && sha256sum ${FILES[*]##*/} > SHA256SUMS)   # dry run: nothing built"
fi

[ -n "$NOTES" ] || {
  NOTES=$OUT/NOTES.md
  [ -f "$NOTES" ] || printf 'Iskra Linux %s\n\nLive images. Turn Secure Boot off first. Check the files with `sha256sum -c SHA256SUMS`.\n' "$VERSION" > "$NOTES"
}

# The one gh call: --draft is hard-coded, and nothing else in this script can publish.
GH=(gh release create "$VERSION" --draft --title "Iskra Linux $VERSION" --notes-file "$NOTES")
[ -z "$REPO" ] || GH+=(--repo "$REPO")
GH+=("${FILES[@]}" "$OUT/SHA256SUMS")
run "${GH[@]}"

echo
echo "For website/download.html (name, size, SHA256):"
for f in "${FILES[@]}"; do
  n=${f##*/}
  if [ -f "$f" ]; then
    printf '%s  %s bytes (%s)  %s\n' "$n" "$(stat -c %s "$f")" "$(numfmt --to=iec --suffix=B "$(stat -c %s "$f")")" "$(sha256sum "$f" | cut -d' ' -f1)"
  else
    printf '%s  (dry run: not built)\n' "$n"
  fi
done
echo
[ "$DRY" = 1 ] && echo "Dry run: nothing was built or uploaded." || echo "Draft created. Publishing it is your own step, on github.com."
