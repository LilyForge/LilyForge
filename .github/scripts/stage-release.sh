#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Check the builds of every platform under <staging>, then bring SHA256SUMS and build.json up to date
# with the files that joined them after the build: the macOS update archive and the signatures.
# With SIGNED=true, every build must have exactly one signed update package, and build.json says so.
#
# usage: SIGNED=true|false stage-release.sh <staging>
set -euo pipefail
export LC_ALL=C

staging=$1
commits=()
for directory in "$staging"/*/; do
  (cd "$directory" && sha256sum --quiet -c SHA256SUMS)
  commits+=("$(jq -r .commit "$directory/build.json")")

  signatures=("$directory"*.sig)
  [ -f "${signatures[0]}" ] || signatures=()
  if [ "${SIGNED:-false}" = true ]; then
    test "${#signatures[@]}" -eq 1 || { echo "::error::$directory has no single signature"; exit 1; }
    test -f "${signatures[0]%.sig}" || { echo "::error::${signatures[0]} signs no file"; exit 1; }
  else
    test "${#signatures[@]}" -eq 0 || { echo "::error::$directory is signed, and should not be"; exit 1; }
  fi

  (
    cd "$directory"
    names=()
    for file in *; do
      case "$file" in SHA256SUMS | build.json) ;; *) names+=("$file") ;; esac
    done
    sha256sum "${names[@]}" > SHA256SUMS
    jq --argjson signed "${SIGNED:-false}" \
      '."updater-signed" = $signed | .artifacts = $ARGS.positional' \
      build.json --args "${names[@]}" > ../build.json
    mv ../build.json build.json
  )
  echo "staged $(basename "$directory")"
done

test "${#commits[@]}" -gt 0 || { echo "::error::no build under $staging"; exit 1; }
if [ "$(printf '%s\n' "${commits[@]}" | sort -u | wc -l)" -ne 1 ]; then
  echo "::error::the platform builds name different commits"
  exit 1
fi
