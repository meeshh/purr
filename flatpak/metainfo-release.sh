#!/bin/bash
# Fills @VERSION@ and @DATE@ in the metainfo, in place: flatpak/metainfo-release.sh <version> <date>
set -euo pipefail
version="${1:?usage: metainfo-release.sh <version> <date>}"
date="${2:?usage: metainfo-release.sh <version> <date>}"
file="$(dirname "$0")/io.github.meeshh.purr.metainfo.xml"
tmp="$file.tmp"
sed -e "s|@VERSION@|$version|g" -e "s|@DATE@|$date|g" "$file" >"$tmp"
mv "$tmp" "$file"
