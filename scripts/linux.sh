#!/bin/bash
# Runs a command in purr's Linux build environment (ci/linux.Dockerfile), in Docker, on any machine: CI's Linux
# jobs run through it, and so can you, on a Mac, before pushing.
#
#   scripts/linux.sh [--arch x86_64|aarch64] [--cache NAME] [--src DIR] [--] [command...]
#
#   --arch    the Linux architecture (default: this machine's). The other one runs emulated: slower, but it works
#             (Docker Desktop on Apple silicon uses Rosetta for x86_64).
#   --cache   names the Docker volumes that keep cargo's downloads and target/ between runs (default: dev), so
#             CI's tests and release builds don't take turns rebuilding each other's.
#   --src     the checkout to mount (default: the one this script is in), e.g. an older tag's.
#   command   what to run in the checkout, by bash (default: cargo fmt --check && cargo test --locked).
#
# The source is mounted at /src, with target/ in a volume rather than in your checkout. CARGO_TERM_COLOR,
# RUSTFLAGS, PURR_VERSION and TARGET pass through.
set -euo pipefail
here=$(cd "$(dirname "$0")/.." && pwd)
src=$here

case "$(uname -m)" in
  arm64 | aarch64) arch=aarch64 ;;
  *) arch=x86_64 ;;
esac
cache=dev
while [ $# -gt 0 ]; do
  case "$1" in
    --arch) arch=${2:?--arch needs x86_64 or aarch64}; shift 2 ;;
    --cache) cache=${2:?--cache needs a name}; shift 2 ;;
    --src) src=$(cd "${2:?--src needs a folder}" && pwd); shift 2 ;;
    --) shift; break ;;
    -h | --help) sed -n '2,16p' "$0" | sed 's/^# \{0,1\}//'; exit 0 ;;
    *) break ;;
  esac
done
case "$arch" in
  x86_64) platform=linux/amd64 ;;
  aarch64) platform=linux/arm64 ;;
  *) echo "unknown --arch $arch: use x86_64 or aarch64" >&2; exit 2 ;;
esac
case "$cache" in
  *[!a-z0-9_-]* | "") echo "--cache takes letters, digits, - and _" >&2; exit 2 ;;
esac
if [ $# -eq 0 ]; then
  set -- 'cargo fmt --check && cargo test --locked'
fi

if ! command -v docker > /dev/null; then
  echo "scripts/linux.sh needs Docker (on a Mac: Docker Desktop, https://docs.docker.com/desktop/)." >&2
  exit 1
fi
if ! docker info > /dev/null 2>&1; then
  echo "Docker isn't running. Start Docker Desktop (or the Docker daemon) and try again." >&2
  exit 1
fi

image="purr-linux:$arch"
# Status to stderr, so a caller can read the command's own last line (linux/release.sh prints the tarball).
docker build --quiet --platform "$platform" --tag "$image" --file "$here/ci/linux.Dockerfile" "$here/ci" >&2
volumes="purr-linux-$arch-$cache"
# A named container, removed when this script ends however it ends: a cancelled CI job (SIGINT, then SIGTERM)
# or a ctrl+c would otherwise leave it running, and a hung one would hold the runner's Docker forever.
name="purr-linux-$arch-$cache-$$"
cleanup() { docker rm --force "$name" > /dev/null 2>&1 || true; }
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM HUP
# In the background, so the traps run as soon as a signal comes rather than after docker run returns.
docker run --rm --init --name "$name" --platform "$platform" \
  --volume "$src:/src" --workdir /src \
  --volume "$volumes-target:/src/target" \
  --volume "$volumes-registry:/usr/local/cargo/registry" \
  --env CARGO_TERM_COLOR --env RUSTFLAGS --env PURR_VERSION --env TARGET \
  "$image" bash -c 'rustup update --no-self-update stable > /dev/null 2>&1 || true; '"$*" &
wait $!
