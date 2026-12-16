#!/usr/bin/env bash
# SPDX-License-Identifier: MIT OR Apache-2.0
#
# Install Ubuntu packages on a hosted Linux runner.
#
# The runner image also lists package archives of Microsoft's, from which nothing here is installed,
# and `apt-get update` fails as a whole when one of them does not answer. They are left out first.
#
# usage: apt-install.sh <apt-get install arguments>...
set -euo pipefail

mapfile -t foreign < <(grep -rl 'packages\.microsoft\.com' /etc/apt/sources.list.d || true)
if [ "${#foreign[@]}" -gt 0 ]; then
  sudo rm -f -- "${foreign[@]}"
fi
sudo apt-get -o Acquire::Retries=3 update
sudo apt-get -o Acquire::Retries=3 install -y "$@"
