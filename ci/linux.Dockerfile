# The Linux build and test environment, for scripts/linux.sh. Ubuntu 22.04 on purpose: release tarballs built
# against its glibc 2.35, like on GitHub's ubuntu-22.04 runner, so they run on distributions that old.
FROM ubuntu:22.04

ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update \
 && apt-get install -y --no-install-recommends build-essential pkg-config curl ca-certificates git \
    libfontconfig1-dev libfreetype6-dev libxkbcommon-dev libwayland-dev libx11-dev \
 && rm -rf /var/lib/apt/lists/*

ENV RUSTUP_HOME=/usr/local/rustup CARGO_HOME=/usr/local/cargo PATH=/usr/local/cargo/bin:$PATH
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
    | sh -s -- -y --no-modify-path --profile minimal --component rustfmt
