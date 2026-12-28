#!/usr/bin/env bash
# Measure exported Rust library code, including the compiler's Rust ABI.
# No JNI symbols, package, installation or device operations.
set -euo pipefail
bin="${ANDROID_HOME:?}/ndk/27.1.12297006/toolchains/llvm/prebuilt/linux-x86_64/bin"
export CARGO_TARGET_DIR="$PWD/target/probes/android"
export CARGO_PROFILE_RELEASE_LTO=off
for target in armv7-linux-androideabi aarch64-linux-android x86_64-linux-android; do
    arch="$target"
    if [[ "$target" = armv7-linux-androideabi ]]; then arch=armv7a-linux-androideabi; fi
    key="${target//-/_}"
    cc="$bin/${arch}24-clang"
    flags="-Clink-arg=-Wl,-z,max-page-size=16384"
    if [[ -n "${RUST_ANDROID_SYSROOT:-}" ]]; then flags="--sysroot=$RUST_ANDROID_SYSROOT $flags"; fi
    env "CC_$key=$cc" "AR_$key=$bin/llvm-ar" "CARGO_TARGET_${key^^}_LINKER=$cc" \
        "CARGO_TARGET_${key^^}_RUSTFLAGS=$flags" \
        cargo rustc --locked --offline --release --target "$target" \
        -p antigem-embedded --no-default-features --crate-type dylib
    lib="$CARGO_TARGET_DIR/$target/release/libantigem_embedded.so"
    printf '%s %s bytes\n' "$target" "$(stat -c '%s' "$lib")"
    "$bin/llvm-readelf" --program-headers "$lib" | grep LOAD
    "$bin/llvm-readelf" --dyn-syms "$lib" | grep -c antigem_embedded
done
