#!/bin/sh
# Measures how fast the terminal it runs in takes output: run it in a purr pane, and in another terminal to
# compare. It prints three kinds of output, each a few times over, and then how long each took. Start purr
# with PURR_STATS set to log its frame timings meanwhile (see docs/usage.md, Debugging).
#
# Usage: scripts/bench.sh [megabytes per kind]   (default 32)

set -eu

mb=${1:-32}
case $mb in '' | *[!0-9]*) echo "usage: $0 [megabytes]" >&2; exit 2 ;; esac
dir=$(mktemp -d)
trap 'rm -rf "$dir"' EXIT INT TERM

now() { perl -MTime::HiRes=time -e 'printf "%.3f\n", time'; }

# The same seeded lines for every run, so runs and terminals compare.
generate() { # kind file
	awk -v kind="$1" -v bytes=$((mb * 1024 * 1024)) 'BEGIN {
		srand(42); size = 0
		while (size < bytes) {
			if (kind == "plain") {
				line = sprintf("%06d  INFO  compiling crate_%d v0.%d.%d (registry+https://example.invalid/index)", n++, int(rand() * 900), int(rand() * 20), int(rand() * 9))
			} else if (kind == "colour") {
				line = sprintf("\033[1;3%dm%-8s\033[0m \033[38;5;%dmsrc/module_%d.rs\033[0m:%d:\033[48;2;%d;%d;%dm %s \033[0m", int(rand() * 7) + 1, "warning", int(rand() * 255), int(rand() * 99), int(rand() * 999), int(rand() * 80), int(rand() * 80), int(rand() * 80), "unused variable")
			} else {
				line = "日本語のテキスト ✓ ✗ → ← ┌──┬──┐ │▀▄█│ 中文字符 한국어 ⚡ 🐈 🚀 ünïcödé"
			}
			print line; size += length(line) + 1
		}
	}' > "$2"
}

for kind in plain colour unicode; do
	generate "$kind" "$dir/$kind"
done

results=""
for kind in plain colour unicode; do
	start=$(now)
	cat "$dir/$kind"
	end=$(now)
	results="$results$(awk -v k="$kind" -v s="$start" -v e="$end" -v mb="$mb" 'BEGIN { t = e - s; printf "%-8s %7.2f s  %8.1f MB/s", k, t, (t > 0 ? mb / t : 0) }')
"
done

printf '\033[0m\033[2J\033[H'
printf 'scripts/bench.sh: %s MB of each kind, in %s\n\n%s' "$mb" "${TERM_PROGRAM:-this terminal}" "$results"
