#!/bin/bash
# Sets up GitHub Actions runners on this Mac for purr's CI and releases, so jobs don't wait for GitHub's runners.
# See "CI runners" in CONTRIBUTING.md.
#
#   scripts/runner.sh setup  [--repo OWNER/NAME] [--count N]   install N runners (default 2) and turn them on
#   scripts/runner.sh status [--repo OWNER/NAME]               what GitHub and this Mac say about them
#   scripts/runner.sh remove [--repo OWNER/NAME]               turn them off and unregister them
#
# --repo defaults to the GitHub repository of this checkout's origin: purr itself for the maintainer, your fork
# otherwise. You need admin rights on it and the GitHub CLI signed in (gh auth login).
#
# setup is safe to run again: it updates runners that are there, re-registers any GitHub has dropped (it does
# that to runners that stay offline too long) and adds missing ones. Then it sets the repository variable
# LOCAL_RUNNERS=true, which moves the workflows onto these runners; remove deletes it first, so jobs go back to
# GitHub's runners before these stop.
set -euo pipefail

root="$HOME/actions-runners"
command=${1:-}
[ $# -gt 0 ] && shift
repo=""
count=2
while [ $# -gt 0 ]; do
  case "$1" in
    --repo) repo=${2:?--repo needs OWNER/NAME}; shift 2 ;;
    --count) count=${2:?--count needs a number}; shift 2 ;;
    *) echo "unknown option $1 (see scripts/runner.sh --help)" >&2; exit 2 ;;
  esac
done

usage() { sed -n '2,15p' "$0" | sed 's/^# \{0,1\}//'; }
say() { printf '%s\n' "$*"; }
warn() { printf 'warning: %s\n' "$*" >&2; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

origin_repo() {
  local url
  url=$(git -C "$(dirname "$0")" remote get-url origin 2>/dev/null) || return 1
  url=${url%.git}
  case "$url" in
    *github.com[:/]*) printf '%s\n' "${url##*github.com[:/]}" ;;
    *) return 1 ;;
  esac
}

preflight() {
  [ "$(uname -s)" = Darwin ] || die "runners for purr run on macOS (the release builds purr.app)"
  command -v gh > /dev/null || die "install the GitHub CLI first: brew install gh"
  gh auth status > /dev/null 2>&1 || die "sign in to GitHub first: gh auth login"
  if [ -z "$repo" ]; then
    repo=$(origin_repo) || die "can't tell the repository from origin; pass --repo OWNER/NAME"
  fi
  case "$repo" in
    */*) ;;
    *) die "--repo takes OWNER/NAME, not $repo" ;;
  esac
  [ "$(gh api "repos/$repo" -q .permissions.admin 2>/dev/null)" = true ] ||
    die "you need admin rights on $repo to add runners"
  case "$count" in
    '' | *[!0-9]*) die "--count takes a number" ;;
  esac
  name=${repo#*/}
}

# The folder and the GitHub name of runner number $1 (1 has no suffix).
dir_of() { if [ "$1" -eq 1 ]; then echo "$root/$name"; else echo "$root/$name-$1"; fi; }
runner_name() { if [ "$1" -eq 1 ]; then echo "$(hostname -s)-$name"; else echo "$(hostname -s)-$name-$1"; fi; }

# The status ("online", "offline") GitHub reports for runner $1, or nothing when it isn't registered.
github_status() {
  gh api "repos/$repo/actions/runners?per_page=100" -q ".runners[] | select(.name == \"$1\") | .status"
}

download_runner() {
  local arch tag version asset digest
  case "$(uname -m)" in
    arm64) arch=arm64 ;;
    *) arch=x64 ;;
  esac
  tag=$(gh api repos/actions/runner/releases/latest -q .tag_name)
  version=${tag#v}
  asset="actions-runner-osx-$arch-$version.tar.gz"
  tarball="$root/.downloads/$asset"
  [ -f "$tarball" ] && return
  mkdir -p "$root/.downloads"
  say "Downloading the GitHub Actions runner $version…"
  gh release download "$tag" --repo actions/runner --pattern "$asset" --dir "$root/.downloads" --clobber
  digest=$(gh api "repos/actions/runner/releases/tags/$tag" -q ".assets[] | select(.name == \"$asset\") | .digest")
  if [ -n "$digest" ]; then
    [ "sha256:$(shasum -a 256 "$tarball" | cut -d ' ' -f 1)" = "$digest" ] ||
      { rm -f "$tarball"; die "the runner download doesn't match its checksum"; }
  fi
}

# The environment jobs run in: a clean PATH (not whatever shell ran this script), with Homebrew, Docker and a
# Rust toolchain of the runner's own, so CI's rustup updates never touch yours.
write_env() {
  local dir=$1 path
  path="$dir/_rust/cargo/bin:/opt/homebrew/opt/rustup/bin:/opt/homebrew/bin:/usr/local/bin:$HOME/.docker/bin"
  path="$path:/usr/bin:/bin:/usr/sbin:/sbin"
  printf '%s\n' "$path" > "$dir/.path"
  printf 'RUSTUP_HOME=%s\nCARGO_HOME=%s\nPATH=%s\n' "$dir/_rust/rustup" "$dir/_rust/cargo" "$path" > "$dir/.env"
}

register() {
  local dir=$1 runner=$2 token
  if [ -f "$dir/.runner" ]; then
    (cd "$dir" && ./svc.sh stop > /dev/null 2>&1 || true; ./svc.sh uninstall > /dev/null 2>&1 || true)
    token=$(gh api -X POST "repos/$repo/actions/runners/remove-token" -q .token)
    (cd "$dir" && ./config.sh remove --token "$token" > /dev/null 2>&1) ||
      rm -f "$dir/.runner" "$dir/.credentials" "$dir/.credentials_rsaparams"
  fi
  token=$(gh api -X POST "repos/$repo/actions/runners/registration-token" -q .token)
  (cd "$dir" && ./config.sh --unattended --url "https://github.com/$repo" --token "$token" --name "$runner" \
    --work _work --replace > /dev/null)
}

# Installs the runner's LaunchAgent if needed and (re)starts it, so it picks up .path and .env.
start_service() {
  local dir=$1
  if grep -q 'not installed' <<< "$(cd "$dir" && ./svc.sh status 2>&1)"; then
    (cd "$dir" && ./svc.sh install > /dev/null)
  fi
  (cd "$dir" && { ./svc.sh stop > /dev/null 2>&1 || true; } && ./svc.sh start > /dev/null)
}

# Whether GitHub says runner $1 is running a job right now.
busy() {
  [ "$(gh api "repos/$repo/actions/runners?per_page=100" -q ".runners[] | select(.name == \"$1\") | .busy")" = true ]
}

setup_one() {
  local i=$1 dir runner state
  dir=$(dir_of "$i")
  runner=$(runner_name "$i")
  if [ ! -x "$dir/config.sh" ]; then
    mkdir -p "$dir"
    tar -xzf "$tarball" -C "$dir"
  fi
  state=$(github_status "$runner")
  if [ ! -f "$dir/.runner" ] || [ -z "$state" ]; then
    say "Registering $runner in $dir…"
    register "$dir" "$runner"
  elif busy "$runner"; then
    say "$runner is running a job; leaving it alone (run setup again later to update it)."
    return
  else
    say "Updating $runner in $dir…"
  fi
  write_env "$dir"
  start_service "$dir"
}

wait_online() {
  local i runner tries
  for i in $(seq 1 "$count"); do
    runner=$(runner_name "$i")
    for tries in $(seq 1 30); do
      [ "$(github_status "$runner")" = online ] && break
      [ "$tries" -eq 30 ] && die "$runner didn't come online; see ~/Library/Logs/actions.runner.*/"
      sleep 2
    done
  done
}

check_machine() {
  if ! command -v docker > /dev/null; then
    warn "no Docker: the Linux jobs will fail. Install Docker Desktop (https://docs.docker.com/desktop/)."
  elif ! docker info > /dev/null 2>&1; then
    warn "Docker isn't running: the Linux jobs fail until it is. Start Docker Desktop."
  fi
  local settings="$HOME/Library/Group Containers/group.com.docker/settings-store.json"
  if [ -f "$settings" ] && [ "$(plutil -extract AutoStart raw "$settings" 2>/dev/null)" != true ]; then
    warn "Docker Desktop doesn't start when you log in, so Linux jobs fail after a restart until you open it."
    warn "  Turn on Settings → General → \"Start Docker Desktop when you sign in to your computer\"."
  fi
  if [ "$(pmset -g 2>/dev/null | awk '$1 == "sleep" { print $2 }')" != 0 ]; then
    warn "this Mac sleeps when idle, and jobs wait while it does. To keep it awake on power:"
    warn "  sudo pmset -c sleep 0"
  fi
}

# Pull requests from forks never run on these runners (the workflows send them to GitHub's), but a fork could
# edit a workflow; requiring approval for every outside contributor's run keeps a person in the loop.
protect_forks() {
  local policy
  policy=$(gh api "repos/$repo/actions/permissions/fork-pr-contributor-approval" -q .approval_policy 2>/dev/null) || return 0
  if [ "$policy" != all_external_contributors ]; then
    gh api -X PUT "repos/$repo/actions/permissions/fork-pr-contributor-approval" \
      -f approval_policy=all_external_contributors > /dev/null
    say "Runs for pull requests from outside contributors now need approval (it was: $policy)."
  fi
}

setup() {
  preflight
  [ "$count" -ge 1 ] || die "--count must be at least 1"
  check_machine
  download_runner
  local i
  for i in $(seq 1 "$count"); do
    setup_one "$i"
  done
  wait_online
  protect_forks
  gh variable set LOCAL_RUNNERS --body true --repo "$repo"
  say "Done: $count runner(s) online for $repo, and LOCAL_RUNNERS=true sends its jobs to them."
}

status() {
  preflight
  say "LOCAL_RUNNERS on $repo: $(gh variable get LOCAL_RUNNERS --repo "$repo" 2>/dev/null || echo 'not set')"
  say "Runners GitHub knows:"
  gh api "repos/$repo/actions/runners?per_page=100" \
    -q '.runners[] | "  \(.name)  \(.status)\(if .busy then ", busy" else "" end)  [\([.labels[].name] | join(","))]"'
  local dir
  for dir in "$root/$name" "$root/$name"-[0-9]*; do
    [ -f "$dir/.runner" ] || continue
    say "On this Mac: $dir: $(cd "$dir" && ./svc.sh status 2>/dev/null | grep -Eo 'Started|Stopped|not installed' | head -1)"
  done
}

remove() {
  preflight
  gh variable delete LOCAL_RUNNERS --repo "$repo" 2> /dev/null && say "LOCAL_RUNNERS deleted: jobs go to GitHub's runners."
  local dir token
  for dir in "$root/$name" "$root/$name"-[0-9]*; do
    [ -f "$dir/.runner" ] || continue
    (cd "$dir" && ./svc.sh stop > /dev/null 2>&1 || true; ./svc.sh uninstall > /dev/null 2>&1 || true)
    token=$(gh api -X POST "repos/$repo/actions/runners/remove-token" -q .token)
    (cd "$dir" && ./config.sh remove --token "$token" > /dev/null) || warn "couldn't unregister $dir"
    say "Removed the runner in $dir (the folder stays; delete it if you like)."
  done
}

case "$command" in
  setup) setup ;;
  status) status ;;
  remove) remove ;;
  -h | --help | help | "") usage ;;
  *) echo "unknown command $command" >&2; usage >&2; exit 2 ;;
esac
