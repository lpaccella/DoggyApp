#!/bin/sh
# Source from the project root only; optional isolated build tools.
export CARGO_HOME="$PWD/.tools/cargo"
export RUSTUP_HOME="$PWD/.tools/rustup"
export PATH="$PWD/.tools/node-v22.23.2-darwin-arm64/bin:$CARGO_HOME/bin:$PATH"
export npm_config_cache="$PWD/.tools/npm-cache"
