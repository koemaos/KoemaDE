#!/bin/sh
# Builds the Arch Linux image and runs `cargo build` and `cargo test` for the
# whole workspace inside it. Exits non-zero if the image, the build or a test
# fails. The repository is mounted read-only; the container's build directory
# and Cargo cache live under ${XDG_CACHE_HOME:-~/.cache}/koema/arch,
# apart from the host's target directory, so neither invalidates the other.
# The host's /dev/udmabuf is passed in, with its group, for the tests that make
# dmabufs without a GPU.
set -eu

repo_root=$(cd "$(dirname "$0")/.." && pwd)
cache_dir="${XDG_CACHE_HOME:-$HOME/.cache}/koema/arch"
image=koema-check:arch

# Created here so they belong to the invoking user, not to the Docker daemon (root).
# One target directory per checkout: git worktrees sharing one overwrite each
# other's builds of the workspace crates.
target_name=target-$(printf '%s' "$repo_root" | cksum | cut -d' ' -f1)
mkdir -p "$cache_dir/home" "$cache_dir/cargo-home" "$cache_dir/$target_name"

# Empty build context: the Dockerfile copies nothing from the repository.
docker build -t "$image" --build-arg UID="$(id -u)" --build-arg GID="$(id -g)" - < "$repo_root/scripts/arch.Dockerfile"

# CARGO_TARGET_DIR overrides the host path in an untracked .cargo/config.toml.
# The sandbox tests of the AppImage reader (koema-appimage/tests/confinamento.rs) need bwrap to make
# user namespaces and mount /proc, which a Docker container does not allow without privileges; they
# run in the host's suite and on the installed system, and are left out here.
exec docker run --rm \
    --user "$(id -u):$(id -g)" \
    --device /dev/udmabuf \
    --group-add "$(stat -c %g /dev/udmabuf)" \
    -e KOEMA_ARCH_CONTAINER=1 \
    -e HOME=/cache/home \
    -e CARGO_HOME=/cache/cargo-home \
    -e CARGO_TARGET_DIR="/cache/$target_name" \
    -v "$cache_dir:/cache" \
    -v "$repo_root:/src:ro" \
    -w /src \
    "$image" \
    sh -c 'rustc --version && cargo build --workspace --locked \
        && cargo test --workspace --locked --no-fail-fast --exclude koema-appimage \
        && cargo test --locked --no-fail-fast -p koema-appimage --lib --bins \
            $(for t in crates/koema-appimage/tests/*.rs; do n=$(basename "$t" .rs); \
                [ "$n" = confinamento ] || printf -- "--test %s " "$n"; done)'
