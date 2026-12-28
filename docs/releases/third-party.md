# Linux dependency inventory

Local inspection of registry packages compiled for the three CLI builds, including build dependencies and procedural macros. Versions and registry checksums are pinned in [Cargo.lock](../../Cargo.lock). See the [release review](../release.md) for target and notice limits.

This software is based in part on the work of the Independent JPEG Group.

| Crate | Version | Cargo license expression | Builds | Notice sources in the cached crate |
| --- | --- | --- | --- | --- |
| adler2 | 2.0.1 | 0BSD OR MIT OR Apache-2.0 | default, full | `LICENSE-0BSD`, `LICENSE-APACHE`, `LICENSE-MIT` |
| ahash | 0.8.17 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| aho-corasick | 1.1.4 | Unlicense OR MIT | default, full | `COPYING`, `LICENSE-MIT`, `UNLICENSE` |
| arraydeque | 0.5.1 | MIT/Apache-2.0 | default, full | `LICENSE` |
| atomic-waker | 1.1.2 | Apache-2.0 OR MIT | default, full | `LICENSE-APACHE`, `LICENSE-MIT`, `LICENSE-THIRD-PARTY` |
| autocfg | 1.5.2 | Apache-2.0 OR MIT | full | `LICENSE-APACHE`, `LICENSE-MIT` |
| base64 | 0.22.1 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| bitflags | 2.10.0 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| block-buffer | 0.10.4 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| bstr | 1.12.1 | MIT OR Apache-2.0 | default, full | `COPYING`, `LICENSE-APACHE`, `LICENSE-MIT` |
| bytes | 1.11.0 | MIT | default, full, lean | `LICENSE` |
| cc | 1.2.49 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| cfg-if | 1.0.4 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| console | 0.16.1 | MIT | default, full | `LICENSE` |
| const-random | 0.1.20 | MIT OR Apache-2.0 | full | `LICENSE-APACHE`, `LICENSE-MIT` |
| const-random-macro | 0.1.18 | MIT OR Apache-2.0 | full | `LICENSE-APACHE`, `LICENSE-MIT` |
| cpufeatures | 0.2.17 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| crc32fast | 1.5.0 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| crunchy | 0.2.4 | MIT | full | `LICENSE` |
| crypto-common | 0.1.7 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| digest | 0.10.7 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| equivalent | 1.0.3 | Apache-2.0 OR MIT | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| fallible-iterator | 0.3.0 | MIT/Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| fallible-streaming-iterator | 0.1.9 | MIT/Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| fastrand | 2.3.0 | Apache-2.0 OR MIT | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| fdeflate | 0.3.7 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| filetime | 0.2.30 | MIT/Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| find-msvc-tools | 0.1.5 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| flate2 | 1.1.5 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| foldhash | 0.2.0 | Zlib | default, full | `LICENSE` |
| futures-channel | 0.3.31 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| futures-core | 0.3.31 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| generic-array | 0.14.7 | MIT | default, full, lean | `LICENSE` |
| getrandom | 0.2.16 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| getrandom | 0.3.4 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| getrandom | 0.4.4 | MIT OR Apache-2.0 | full | `LICENSE-APACHE`, `LICENSE-MIT` |
| globset | 0.4.18 | Unlicense OR MIT | default, full | `COPYING`, `LICENSE-MIT`, `UNLICENSE` |
| hashbrown | 0.14.5 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| hashbrown | 0.17.2 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| hashlink | 0.12.3 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| hashlink | 0.9.1 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| http | 1.4.0 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| http-body | 1.0.1 | MIT | default, full | `LICENSE` |
| http-body-util | 0.1.3 | MIT | default, full | `LICENSE` |
| httparse | 1.10.1 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| httpdate | 1.0.3 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| hyper | 1.8.1 | MIT | default, full | `LICENSE` |
| hyper-util | 0.1.19 | MIT | default, full | `LICENSE` |
| indexmap | 2.15.0 | Apache-2.0 OR MIT | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| itoa | 1.0.15 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| jpeg-decoder | 0.3.2 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| libc | 0.2.192 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| libsqlite3-sys | 0.30.1 | MIT | default, full, lean | `LICENSE`, `sqlite3/sqlite3.c` |
| linux-raw-sys | 0.11.0 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | default, full, lean | `COPYRIGHT`, `LICENSE-APACHE`, `LICENSE-Apache-2.0_WITH_LLVM-exception`, `LICENSE-MIT` |
| log | 0.4.29 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| memchr | 2.7.6 | Unlicense OR MIT | default, full, lean | `COPYING`, `LICENSE-MIT`, `UNLICENSE` |
| miniz_oxide | 0.8.9 | MIT OR Zlib OR Apache-2.0 | default, full | `LICENSE`, `LICENSE-APACHE.md`, `LICENSE-MIT.md`, `LICENSE-ZLIB.md` |
| mio | 1.1.1 | MIT | default, full | `LICENSE` |
| num-traits | 0.2.19 | MIT OR Apache-2.0 | full | `LICENSE-APACHE`, `LICENSE-MIT` |
| once_cell | 1.21.3 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| pin-project-lite | 0.2.16 | Apache-2.0 OR MIT | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| pin-utils | 0.1.0 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| pkg-config | 0.3.34 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| png | 0.18.1 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| portable-atomic | 1.15.0 | Apache-2.0 OR MIT | full | `LICENSE-APACHE`, `LICENSE-MIT` |
| proc-macro2 | 1.0.103 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| quote | 1.0.42 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| regex-automata | 0.4.13 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| regex-lite | 0.1.8 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| regex-syntax | 0.8.8 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| rhai | 1.28.0 | MIT OR Apache-2.0 | full | `LICENSE-APACHE.txt`, `LICENSE-MIT.txt` |
| rhai_codegen | 3.3.0 | MIT OR Apache-2.0 | full | Metadata only, review required |
| ring | 0.17.14 | Apache-2.0 AND ISC | default, full | `LICENSE`, `LICENSE-BoringSSL`, `LICENSE-other-bits` |
| rusqlite | 0.32.1 | MIT | default, full, lean | `LICENSE` |
| rustix | 1.1.2 | Apache-2.0 WITH LLVM-exception OR Apache-2.0 OR MIT | default, full, lean | `COPYRIGHT`, `LICENSE-APACHE`, `LICENSE-Apache-2.0_WITH_LLVM-exception`, `LICENSE-MIT` |
| rustls | 0.23.35 | Apache-2.0 OR ISC OR MIT | default, full | `LICENSE-APACHE`, `LICENSE-ISC`, `LICENSE-MIT` |
| rustls-pki-types | 1.13.1 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| rustls-webpki | 0.103.8 | ISC | default, full | `LICENSE` |
| ryu | 1.0.20 | Apache-2.0 OR BSL-1.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-BOOST` |
| semver | 1.0.28 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| serde | 1.0.228 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| serde_core | 1.0.228 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| serde_derive | 1.0.228 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| serde_json | 1.0.145 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| sha2 | 0.10.9 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| shlex | 1.3.0 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| simd-adler32 | 0.3.7 | MIT | default, full | `LICENSE.md` |
| smallvec | 1.15.1 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| smartstring | 1.0.1 | MPL-2.0+ | full | `LICENCE.md` |
| socket2 | 0.6.1 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| static_assertions | 1.1.0 | MIT OR Apache-2.0 | full | `LICENSE-APACHE`, `LICENSE-MIT` |
| subtle | 2.6.1 | BSD-3-Clause | default, full | `LICENSE` |
| syn | 2.0.111 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| tar | 0.4.47 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| tempfile | 3.23.0 | MIT OR Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| thin-vec | 0.2.21 | MIT OR Apache-2.0 | full | `LICENSE-APACHE`, `LICENSE-MIT` |
| tiny-keccak | 2.0.2 | CC0-1.0 | full | `LICENSE` |
| tinyvec | 1.13.3 | Zlib OR Apache-2.0 OR MIT | default, full | `LICENSE-APACHE.md`, `LICENSE-MIT.md`, `LICENSE-ZLIB.md` |
| tokio | 1.48.0 | MIT | default, full | `LICENSE` |
| tokio-macros | 2.6.0 | MIT | default, full | `LICENSE` |
| tokio-rustls | 0.26.4 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| try-lock | 0.2.5 | MIT | default, full | `LICENSE` |
| typed-path | 0.12.4 | MIT OR Apache-2.0 | default, full | `LICENSE-APACHE`, `LICENSE-MIT` |
| typenum | 1.19.0 | MIT OR Apache-2.0 | default, full, lean | `LICENSE`, `LICENSE-APACHE`, `LICENSE-MIT` |
| unicode-ident | 1.0.22 | (MIT OR Apache-2.0) AND Unicode-3.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT`, `LICENSE-UNICODE` |
| unicode-normalization | 0.1.26 | (MIT OR Apache-2.0) AND Unicode-3.0 | default, full | `COPYRIGHT`, `LICENSE-APACHE`, `LICENSE-MIT`, `LICENSE-UNICODE` |
| untrusted | 0.9.0 | ISC | default, full | `LICENSE.txt` |
| vcpkg | 0.2.15 | MIT/Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| version_check | 0.9.5 | MIT/Apache-2.0 | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| want | 0.3.1 | MIT | default, full | `LICENSE` |
| webpki-roots | 1.0.4 | CDLA-Permissive-2.0 | default, full | `LICENSE` |
| yaml-rust2 | 0.13.2 | MIT OR Apache-2.0 | default, full | `Apache-LICENSE`, `MIT-LICENSE` |
| zerocopy | 0.8.66 | BSD-2-Clause OR Apache-2.0 OR MIT | default, full, lean | `LICENSE-APACHE`, `LICENSE-BSD`, `LICENSE-MIT` |
| zeroize | 1.9.1 | Apache-2.0 OR MIT | default, full, lean | `LICENSE-APACHE`, `LICENSE-MIT` |
| zip | 7.3.0 | MIT | default, full | `LICENSE` |
