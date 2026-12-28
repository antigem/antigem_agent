#!/usr/bin/env bash
# Local P04 feasibility only. Uses pre-existing NDK and Rust sources. No
# rustup target installation, packaging, device access or app build.
set -euo pipefail
ndk_bin="${ANDROID_HOME:?Set ANDROID_HOME}/ndk/27.1.12297006/toolchains/llvm/prebuilt/linux-x86_64/bin"
test -x "$ndk_bin/llvm-ar"
mkdir -p target/probes
export CARGO_TARGET_DIR="$PWD/target/probes/android"
for target in armv7-linux-androideabi aarch64-linux-android x86_64-linux-android
do
    case "$target" in
        armv7-linux-androideabi) arch=armv7a-linux-androideabi ;;
        *) arch="$target" ;;
    esac
    key="${target//-/_}"
    linker="$ndk_bin/${arch}24-clang"
    for variant in host portable
    do
        options=()
        if [[ "$variant" == host ]]; then options+=(--no-default-features); fi
        flags="-Clink-arg=-Wl,-z,max-page-size=16384"
        build=(-Zbuild-std=std,panic_unwind)
        bootstrap=(RUSTC_BOOTSTRAP=1)
        if [[ -n "${RUST_ANDROID_SYSROOT:-}" ]]; then
            flags="--sysroot=$RUST_ANDROID_SYSROOT $flags"
            build=()
            bootstrap=()
        fi
        env "${bootstrap[@]}" "CC_$key=$linker" "AR_$key=$ndk_bin/llvm-ar" \
            "CARGO_TARGET_${key^^}_LINKER=$linker" \
            "CARGO_TARGET_${key^^}_RUSTFLAGS=$flags" \
            cargo "${build[@]}" build -j 2 --offline --locked --release --target "$target" -p antigem-cli "${options[@]}"
        binary="$CARGO_TARGET_DIR/$target/release/antigem"
        cp "$binary" "target/probes/$target.$variant"
        printf '%s %s %s bytes\n' "$target" "$variant" "$(stat -c '%s' "$binary")"
        "$ndk_bin/llvm-readelf" --program-headers "$binary" | grep LOAD
    done
done
