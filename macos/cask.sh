#!/bin/sh
# Prints the Homebrew cask for a release, for the meeshh/homebrew-tap repository (Casks/purr.rb).
#   macos/cask.sh <version> <sha256 of the release zip> <notarized: true|false>
#
# A build that isn't notarized gets its quarantine attribute removed after install; otherwise
# Gatekeeper refuses to open it ("Apple could not verify…") until it is allowed in System Settings.
set -eu
[ $# -eq 3 ] || { echo "usage: $0 <version> <sha256> <notarized: true|false>" >&2; exit 1; }
version=$1 sha256=$2 notarized=$3

cat <<EOF
cask "purr" do
  version "$version"
  sha256 "$sha256"

  url "https://github.com/meeshh/purr/releases/download/v#{version}/purr-#{version}-macos-universal.zip"
  name "purr"
  desc "Small, fast GPU terminal with kitty-style layouts and an agent mode"
  homepage "https://github.com/meeshh/purr"

  livecheck do
    url :url
    strategy :github_latest
  end

  # macOS 11 (Big Sur), purr's minimum, is also the oldest release Homebrew runs on.
  depends_on :macos

  app "purr.app"
  binary "#{appdir}/purr.app/Contents/MacOS/purr"
EOF

if [ "$notarized" != true ]; then
  cat <<'EOF'

  # This build is signed ad hoc, not notarized.
  postflight_steps do
    run "/usr/bin/xattr", args: ["-dr", "com.apple.quarantine", "{{appdir}}/purr.app"]
  end
EOF
fi

cat <<'EOF'

  # brew upgrade runs `uninstall quit:` and would close purr mid-upgrade, so it has none.
  # zap runs only on `brew uninstall --zap`.
  zap quit:  "dev.purr.terminal",
      trash: "~/Library/Application Support/purr"
end
EOF
