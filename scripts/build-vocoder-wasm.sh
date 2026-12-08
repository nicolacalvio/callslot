#!/usr/bin/env sh
# SPDX-License-Identifier: GPL-2.0-or-later
set -eu

cd "$(dirname "$0")/.."
root=$PWD
build="${WASM_VOCODER_BUILD_DIR:-$root/target/vocoder-wasm}"
out="${1:-$root/dist}"
mkdir -p "$build" "$out"
out=$(cd "$out" && pwd)

emcmake cmake -S third_party/mbelib-neo -B "$build" \
    -DCMAKE_BUILD_TYPE=Release \
    -DMBELIB_BUILD_TESTS=OFF -DMBELIB_BUILD_EXAMPLES=OFF \
    -DMBELIB_ENABLE_SIMD=OFF -DMBELIB_ENABLE_NATIVE=OFF \
    -DMBELIB_ENABLE_HARDENING=OFF -DMBELIB_WARNINGS_AS_ERRORS=OFF \
    -DFETCHCONTENT_SOURCE_DIR_MBELIB_PFFFT="$root/third_party/pffft"
cmake --build "$build" --target mbe-static --parallel 2

emcc -O3 -DMBE_STATIC -Ithird_party/mbelib-neo/include \
    air/vocoder.c "$build/libmbe-neo.a" --no-entry \
    -sMODULARIZE=1 -sEXPORT_ES6=1 -sENVIRONMENT=web,node \
    -sFILESYSTEM=0 -sALLOW_MEMORY_GROWTH=1 \
    '-sEXPORTED_RUNTIME_METHODS=["HEAP16","HEAPU8"]' \
    '-sEXPORTED_FUNCTIONS=["_malloc","_free","_cs_vocoder_new","_cs_vocoder_free","_cs_vocoder_reset","_cs_encode","_cs_decode"]' \
    -o "$out/dmr-vocoder.mjs"
mv "$out/dmr-vocoder.mjs" "$out/dmr-vocoder.js"

tar --exclude=.git --exclude=build --exclude=target -czf "$out/dmr-vocoder-source.tar.gz" \
    air/vocoder.c scripts/build-vocoder-wasm.sh third_party/mbelib-neo third_party/pffft
