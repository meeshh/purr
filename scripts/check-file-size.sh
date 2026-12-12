#!/bin/sh
# Fails when a Rust source file has more than MAX_LINES lines of code before its test module, CodeScene's "large
# file" rule. Tests don't count: they are long by nature and live at the end of the file they test.
#
# Usage: scripts/check-file-size.sh [max-lines]

set -eu

max=${1:-400}
status=0
cd "$(dirname "$0")/.."

for file in $(find src -name '*.rs' | sort); do
	lines=$(awk '/^#\[cfg\(test\)\]/ { exit } { n++ } END { print n + 0 }' "$file")
	if [ "$lines" -gt "$max" ]; then
		echo "$file: $lines lines of code (the limit is $max). Split it by concern into smaller modules."
		status=1
	fi
done

exit $status
