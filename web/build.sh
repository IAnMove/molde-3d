#!/usr/bin/env bash
# Ejecutar con bash desde Linux/WSL. Solo la compilación requiere dependencias.
set -eu
cd "$(dirname "$0")/.."
export CC_wasm32_unknown_unknown=clang
export CXX_wasm32_unknown_unknown=clang++
export AR_wasm32_unknown_unknown=llvm-ar
# Funciones de los objetos de C usados por el atlas sin libc en wasm32.
export CFLAGS_wasm32_unknown_unknown="-Dfloorf=__builtin_floorf -Dlog2f=__builtin_log2f -Dfrexpf=__builtin_frexpf -Dldexpf=__builtin_ldexpf -Dceilf=__builtin_ceilf -Dcosf=__builtin_cosf"
cargo build --locked --release --target wasm32-unknown-unknown -p molde-web "$@"
wasm-bindgen --target web --out-dir web/pkg --no-typescript "${CARGO_TARGET_DIR:-target}/wasm32-unknown-unknown/release/molde_web.wasm"
if [ "${MOLDE_WASM_ONLY:-0}" != 1 ]; then
  npm --prefix web ci
  npm --prefix web run build
fi
