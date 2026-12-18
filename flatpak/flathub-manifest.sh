#!/bin/bash
# Prints the Flathub manifest: flatpak/flathub-manifest.sh <tag> <commit>
# It is the manifest here with the `type: dir` source swapped for the release tag, and the version for the metainfo.
set -euo pipefail
tag="${1:?usage: flathub-manifest.sh <tag> <commit>}"
commit="${2:?usage: flathub-manifest.sh <tag> <commit>}"
manifest="$(dirname "$0")/io.github.meeshh.purr.yml"
sed \
  -e "s|^\( *\)- type: dir\$|\1- type: git\n\1  url: https://github.com/meeshh/purr.git\n\1  tag: $tag\n\1  commit: $commit|" \
  -e '/^ *path: \.\.$/d' \
  -e '/^ *skip:$/,/^ *- \.git$/d' \
  -e "s|PURR_VERSION: ''|PURR_VERSION: '${tag#v}'|" \
  -e "s|PURR_DATE: ''|PURR_DATE: '$(date -u +%F)'|" \
  "$manifest"
