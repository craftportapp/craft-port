#!/bin/sh
set -eux

cleanup() {
    # Remove workspace artifacts so only external dependencies are cached
    rm -rf /workspace/.ci-cache/target/debug/incremental \
        /workspace/.ci-cache/target/debug/craft-port* \
        /workspace/.ci-cache/target/debug/deps/craft_port* \
        /workspace/.ci-cache/target/debug/deps/craftport_* \
        /workspace/.ci-cache/target/debug/deps/libcraftport_* \
        /workspace/.ci-cache/target/debug/deps/xtask*
    chown -R "${HOST_UID}:${HOST_GID}" /workspace/.ci-cache
    apk cache clean
}
trap cleanup EXIT

apk update
apk add \
    build-base \
    pkgconf \
    rust \
    cargo \
    clippy \
    gtk4.0-dev \
    libadwaita-dev \
    openssl-dev \
    glib-dev \
    libxml2-utils

rustc --version
cargo --version

cargo clippy --workspace --all-targets -- -D warnings
cargo build --workspace --verbose
cargo test --workspace --verbose --no-fail-fast