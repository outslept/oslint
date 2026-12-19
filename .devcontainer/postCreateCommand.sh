#!/bin/bash
set -eu

# Install the toolchain pinned by rust-toolchain.toml.
rustup show

# The Zed extension compiles to wasm32-wasip2.
rustup target add wasm32-wasip2
