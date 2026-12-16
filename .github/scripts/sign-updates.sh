#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Sign the update package of every build under <staging>, writing <signatures>/<target>/<package>.sig.
# The key and the signature have the updater's format: a minisign file, encoded in base64.
#
# usage: sign-updates.sh <staging> <signatures>
set -euo pipefail

staging=$1
signatures=$2
: "${TAURI_SIGNING_PRIVATE_KEY:?the release environment holds no signing key}"
: "${TAURI_SIGNING_PRIVATE_KEY_PASSWORD:?the release environment holds no password for the signing key}"

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT
umask 077
printf '%s' "$TAURI_SIGNING_PRIVATE_KEY" | base64 -d > "$work/key"

# What installed copies trust. A signature they would refuse is an error here, not for them.
public=$(sed -n 's/.*"pubkey": *"\([^"]*\)".*/\1/p' apps/lilyforge/src-tauri/tauri.conf.json |
  base64 -d | sed -n 2p)

signed=0
for directory in "$staging"/*/; do
  target=$(basename "$directory")
  # Built minutes ago by the jobs before this one: the checksums catch a damaged transfer. The macOS
  # update archive is not listed in them yet.
  (cd "$directory" && sha256sum --quiet -c SHA256SUMS)
  case "$target" in
    *-apple-darwin) pattern='*.app.tar.gz' ;;
    *-windows-msvc) pattern='*-setup.exe' ;;
    *-linux-gnu) pattern='*.AppImage' ;;
    *) echo "::error::no update package is known for $target"; exit 1 ;;
  esac
  packages=("$directory"$pattern)
  if [ "${#packages[@]}" -ne 1 ] || [ ! -f "${packages[0]}" ]; then
    echo "::error::$target has no single file matching $pattern"
    exit 1
  fi
  package=${packages[0]}
  name=$(basename "$package")
  printf '%s\n' "$TAURI_SIGNING_PRIVATE_KEY_PASSWORD" |
    minisign -S -s "$work/key" -m "$package" -x "$work/signature" \
      -t "timestamp:$(date +%s)	file:$name" > /dev/null
  minisign -V -P "$public" -m "$package" -x "$work/signature" > /dev/null
  mkdir -p "$signatures/$target"
  base64 < "$work/signature" | tr -d '\n' > "$signatures/$target/$name.sig"
  rm "$work/signature"
  echo "signed $target/$name"
  signed=$((signed + 1))
done
test "$signed" -gt 0 || { echo "::error::nothing to sign under $staging"; exit 1; }
