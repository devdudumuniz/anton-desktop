# The source tree is mounted read-only during QA/build jobs. This image contains
# only the toolchain and Cargo's locked, public dependencies, never host data.
FROM rust:1.100.0-bookworm@sha256:75d26c23c24cc6ea1cdabf0714a6bff8fd7bf3248716043fd7ae86dac7f41b94

RUN apt-get update \
    && apt-get install -y --no-install-recommends \
       binutils-mingw-w64-x86-64 gcc-mingw-w64-x86-64 g++-mingw-w64-x86-64 \
    && rm -rf /var/lib/apt/lists/* \
    && rustup target add x86_64-pc-windows-gnu \
    && rustup component add rustfmt

WORKDIR /locked-dependencies
COPY Cargo.toml Cargo.lock ./
COPY crates/core/Cargo.toml crates/core/Cargo.toml
COPY crates/shapes/Cargo.toml crates/shapes/Cargo.toml
COPY crates/motion/Cargo.toml crates/motion/Cargo.toml
COPY crates/compose/Cargo.toml crates/compose/Cargo.toml
COPY crates/platform/Cargo.toml crates/platform/Cargo.toml
COPY crates/shell/Cargo.toml crates/shell/Cargo.toml
RUN for crate in core shapes motion compose platform; do \
        mkdir -p "crates/$crate/src"; printf '' > "crates/$crate/src/lib.rs"; \
    done \
    && mkdir -p crates/shell/src \
    && printf 'fn main() {}\n' > crates/shell/src/main.rs \
    && cargo fetch --locked --target x86_64-pc-windows-gnu \
    && cargo fetch --locked --target x86_64-unknown-linux-gnu

ENV CARGO_NET_OFFLINE=true \
    CARGO_TARGET_X86_64_PC_WINDOWS_GNU_LINKER=x86_64-w64-mingw32-gcc \
    CC_x86_64_pc_windows_gnu=x86_64-w64-mingw32-gcc \
    CXX_x86_64_pc_windows_gnu=x86_64-w64-mingw32-g++ \
    WINDRES=x86_64-w64-mingw32-windres
WORKDIR /src
