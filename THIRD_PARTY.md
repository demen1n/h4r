# Third-party dependency inventory

Checked on 2026-11-01 against the exact versions in `Cargo.lock`, using
`cargo metadata --locked --format-version 1` and locally downloaded crate sources.
Logging dependencies were added on 2026-11-15 using locked Cargo metadata.
The audio packages (`cpal`, `symphonia` and what they need) were added on 2026-12-31 the same way,
`chrono` (local time in the list of saved games) and what it needs on 2027-01-02.
The inventory includes target-specific packages, not just the current macOS build: most of
those that came with `cpal` are bindings for Windows, Android and the web.

All 142 external packages declare a GPLv3-compatible license option, permissive for all but
the four `symphonia` packages (MPL-2.0, see below).
For this review, MIT can be selected wherever it is offered; `foldhash` and
`zlib-rs` use Zlib. `unicode-ident` additionally includes Unicode-3.0 data terms. Older `MIT/Apache-2.0` metadata denotes alternative licenses.
These packages retain their upstream licenses; they are not relicensed by h4r.

| Package | Version | Declared license |
| --- | --- | --- |
| [adler2](https://crates.io/crates/adler2/2.0.1) | 2.0.1 | 0BSD OR MIT OR Apache-2.0 |
| [aho-corasick](https://crates.io/crates/aho-corasick/1.1.5) | 1.1.5 | Unlicense OR MIT |
| [allocator-api2](https://crates.io/crates/allocator-api2/0.2.21) | 0.2.21 | MIT OR Apache-2.0 |
| [alsa](https://crates.io/crates/alsa/0.11.0) | 0.11.0 | Apache-2.0/MIT |
| [alsa-sys](https://crates.io/crates/alsa-sys/0.4.0) | 0.4.0 | MIT |
| [android_system_properties](https://crates.io/crates/android_system_properties/0.1.7) | 0.1.7 | MIT OR Apache-2.0 |
| [autocfg](https://crates.io/crates/autocfg/1.5.1) | 1.5.1 | Apache-2.0 OR MIT |
| [bitflags](https://crates.io/crates/bitflags/1.3.2) | 1.3.2 | MIT/Apache-2.0 |
| [bitflags](https://crates.io/crates/bitflags/2.13.4) | 2.13.4 | MIT OR Apache-2.0 |
| [block2](https://crates.io/crates/block2/0.6.2) | 0.6.2 | MIT |
| [bumpalo](https://crates.io/crates/bumpalo/3.20.4) | 3.20.4 | MIT OR Apache-2.0 |
| [bytemuck](https://crates.io/crates/bytemuck/1.25.2) | 1.25.2 | Zlib OR Apache-2.0 OR MIT |
| [byteorder](https://crates.io/crates/byteorder/1.5.0) | 1.5.0 | Unlicense OR MIT |
| [cc](https://crates.io/crates/cc/1.17.0) | 1.17.0 | MIT OR Apache-2.0 |
| [cfg-if](https://crates.io/crates/cfg-if/1.0.5) | 1.0.5 | MIT OR Apache-2.0 |
| [chrono](https://crates.io/crates/chrono/0.4.46) | 0.4.46 | MIT OR Apache-2.0 |
| [color_quant](https://crates.io/crates/color_quant/1.1.0) | 1.1.0 | MIT |
| [core-foundation-sys](https://crates.io/crates/core-foundation-sys/0.8.7) | 0.8.7 | MIT OR Apache-2.0 |
| [core_maths](https://crates.io/crates/core_maths/0.1.1) | 0.1.1 | MIT |
| [coreaudio-rs](https://crates.io/crates/coreaudio-rs/0.14.2) | 0.14.2 | MIT/Apache-2.0 |
| [cpal](https://crates.io/crates/cpal/0.18.2) | 0.18.2 | Apache-2.0 |
| [crc32fast](https://crates.io/crates/crc32fast/1.5.3) | 1.5.3 | MIT OR Apache-2.0 |
| [dasp_sample](https://crates.io/crates/dasp_sample/0.11.0) | 0.11.0 | MIT OR Apache-2.0 |
| [dispatch2](https://crates.io/crates/dispatch2/0.3.1) | 0.3.1 | Zlib OR Apache-2.0 OR MIT |
| [env_filter](https://crates.io/crates/env_filter/2.0.0) | 2.0.0 | MIT OR Apache-2.0 |
| [env_logger](https://crates.io/crates/env_logger/0.11.11) | 0.11.11 | MIT OR Apache-2.0 |
| [equivalent](https://crates.io/crates/equivalent/1.0.3) | 1.0.3 | Apache-2.0 OR MIT |
| [fdeflate](https://crates.io/crates/fdeflate/0.3.7) | 0.3.7 | MIT OR Apache-2.0 |
| [find-msvc-tools](https://crates.io/crates/find-msvc-tools/0.1.19) | 0.1.19 | MIT OR Apache-2.0 |
| [flate2](https://crates.io/crates/flate2/1.1.10) | 1.1.10 | MIT OR Apache-2.0 |
| [foldhash](https://crates.io/crates/foldhash/0.1.5) | 0.1.5 | Zlib |
| [fontdue](https://crates.io/crates/fontdue/0.9.5) | 0.9.5 | MIT OR Apache-2.0 OR Zlib |
| [futures-core](https://crates.io/crates/futures-core/0.3.34) | 0.3.34 | MIT OR Apache-2.0 |
| [futures-task](https://crates.io/crates/futures-task/0.3.34) | 0.3.34 | MIT OR Apache-2.0 |
| [futures-util](https://crates.io/crates/futures-util/0.3.34) | 0.3.34 | MIT OR Apache-2.0 |
| [glam](https://crates.io/crates/glam/0.27.0) | 0.27.0 | MIT OR Apache-2.0 |
| [hashbrown](https://crates.io/crates/hashbrown/0.15.5) | 0.15.5 | MIT OR Apache-2.0 |
| [hashbrown](https://crates.io/crates/hashbrown/0.17.2) | 0.17.2 | MIT OR Apache-2.0 |
| [iana-time-zone](https://crates.io/crates/iana-time-zone/0.1.65) | 0.1.65 | MIT OR Apache-2.0 |
| [iana-time-zone-haiku](https://crates.io/crates/iana-time-zone-haiku/0.1.2) | 0.1.2 | MIT OR Apache-2.0 |
| [image](https://crates.io/crates/image/0.24.9) | 0.24.9 | MIT OR Apache-2.0 |
| [indexmap](https://crates.io/crates/indexmap/2.15.0) | 2.15.0 | Apache-2.0 OR MIT |
| [itoa](https://crates.io/crates/itoa/1.0.18) | 1.0.18 | MIT OR Apache-2.0 |
| [jni](https://crates.io/crates/jni/0.22.5) | 0.22.5 | MIT OR Apache-2.0 |
| [jni-macros](https://crates.io/crates/jni-macros/0.22.5) | 0.22.5 | MIT OR Apache-2.0 |
| [jni-sys](https://crates.io/crates/jni-sys/0.3.1) | 0.3.1 | MIT OR Apache-2.0 |
| [jni-sys](https://crates.io/crates/jni-sys/0.4.1) | 0.4.1 | MIT OR Apache-2.0 |
| [jni-sys-macros](https://crates.io/crates/jni-sys-macros/0.4.1) | 0.4.1 | MIT OR Apache-2.0 |
| [js-sys](https://crates.io/crates/js-sys/0.3.108) | 0.3.108 | MIT OR Apache-2.0 |
| [lazy_static](https://crates.io/crates/lazy_static/1.5.1) | 1.5.1 | MIT OR Apache-2.0 |
| [libc](https://crates.io/crates/libc/0.2.191) | 0.2.191 | MIT OR Apache-2.0 |
| [libm](https://crates.io/crates/libm/0.2.16) | 0.2.16 | MIT |
| [log](https://crates.io/crates/log/0.4.35) | 0.4.35 | MIT OR Apache-2.0 |
| [mach2](https://crates.io/crates/mach2/0.6.0) | 0.6.0 | BSD-2-Clause OR MIT OR Apache-2.0 |
| [macroquad](https://crates.io/crates/macroquad/0.4.16) | 0.4.16 | MIT OR Apache-2.0 |
| [macroquad_macro](https://crates.io/crates/macroquad_macro/0.1.8) | 0.1.8 | MIT/Apache-2.0 |
| [malloc_buf](https://crates.io/crates/malloc_buf/0.0.6) | 0.0.6 | MIT |
| [memchr](https://crates.io/crates/memchr/2.8.3) | 2.8.3 | Unlicense OR MIT |
| [miniquad](https://crates.io/crates/miniquad/0.4.11) | 0.4.11 | MIT OR Apache-2.0 |
| [miniz_oxide](https://crates.io/crates/miniz_oxide/0.8.9) | 0.8.9 | MIT OR Zlib OR Apache-2.0 |
| [miniz_oxide](https://crates.io/crates/miniz_oxide/0.9.1) | 0.9.1 | MIT OR Zlib OR Apache-2.0 |
| [ndk](https://crates.io/crates/ndk/0.9.0) | 0.9.0 | MIT OR Apache-2.0 |
| [ndk-context](https://crates.io/crates/ndk-context/0.1.1) | 0.1.1 | MIT OR Apache-2.0 |
| [ndk-sys](https://crates.io/crates/ndk-sys/0.2.2) | 0.2.2 | MIT OR Apache-2.0 |
| [ndk-sys](https://crates.io/crates/ndk-sys/0.6.0+11769913) | 0.6.0+11769913 | MIT OR Apache-2.0 |
| [num-complex](https://crates.io/crates/num-complex/0.4.6) | 0.4.6 | MIT OR Apache-2.0 |
| [num-derive](https://crates.io/crates/num-derive/0.4.2) | 0.4.2 | MIT OR Apache-2.0 |
| [num-traits](https://crates.io/crates/num-traits/0.2.19) | 0.2.19 | MIT OR Apache-2.0 |
| [num_enum](https://crates.io/crates/num_enum/0.7.7) | 0.7.7 | BSD-3-Clause OR MIT OR Apache-2.0 |
| [num_enum_derive](https://crates.io/crates/num_enum_derive/0.7.7) | 0.7.7 | BSD-3-Clause OR MIT OR Apache-2.0 |
| [objc-rs](https://crates.io/crates/objc-rs/0.2.8) | 0.2.8 | MIT |
| [objc2](https://crates.io/crates/objc2/0.6.5) | 0.6.5 | MIT |
| [objc2-audio-toolbox](https://crates.io/crates/objc2-audio-toolbox/0.3.2) | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| [objc2-avf-audio](https://crates.io/crates/objc2-avf-audio/0.3.2) | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| [objc2-core-audio](https://crates.io/crates/objc2-core-audio/0.3.2) | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| [objc2-core-audio-types](https://crates.io/crates/objc2-core-audio-types/0.3.2) | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| [objc2-core-foundation](https://crates.io/crates/objc2-core-foundation/0.3.2) | 0.3.2 | Zlib OR Apache-2.0 OR MIT |
| [objc2-encode](https://crates.io/crates/objc2-encode/4.1.0) | 4.1.0 | MIT |
| [objc2-foundation](https://crates.io/crates/objc2-foundation/0.3.2) | 0.3.2 | MIT |
| [pin-project-lite](https://crates.io/crates/pin-project-lite/0.2.19) | 0.2.19 | Apache-2.0 OR MIT |
| [pkg-config](https://crates.io/crates/pkg-config/0.3.34) | 0.3.34 | MIT OR Apache-2.0 |
| [png](https://crates.io/crates/png/0.17.16) | 0.17.16 | MIT OR Apache-2.0 |
| [proc-macro-crate](https://crates.io/crates/proc-macro-crate/3.5.0) | 3.5.0 | MIT OR Apache-2.0 |
| [proc-macro2](https://crates.io/crates/proc-macro2/1.0.107) | 1.0.107 | MIT OR Apache-2.0 |
| [quad-rand](https://crates.io/crates/quad-rand/0.2.3) | 0.2.3 | MIT |
| [quote](https://crates.io/crates/quote/1.0.47) | 1.0.47 | MIT OR Apache-2.0 |
| [regex](https://crates.io/crates/regex/1.13.1) | 1.13.1 | MIT OR Apache-2.0 |
| [regex-automata](https://crates.io/crates/regex-automata/0.4.18) | 0.4.18 | MIT OR Apache-2.0 |
| [regex-lite](https://crates.io/crates/regex-lite/0.1.9) | 0.1.9 | MIT OR Apache-2.0 |
| [regex-syntax](https://crates.io/crates/regex-syntax/0.8.11) | 0.8.11 | MIT OR Apache-2.0 |
| [rustc_version](https://crates.io/crates/rustc_version/0.4.1) | 0.4.1 | MIT OR Apache-2.0 |
| [rustversion](https://crates.io/crates/rustversion/1.0.23) | 1.0.23 | MIT OR Apache-2.0 |
| [semver](https://crates.io/crates/semver/1.0.28) | 1.0.28 | MIT OR Apache-2.0 |
| [serde](https://crates.io/crates/serde/1.0.229) | 1.0.229 | MIT OR Apache-2.0 |
| [serde_core](https://crates.io/crates/serde_core/1.0.229) | 1.0.229 | MIT OR Apache-2.0 |
| [serde_derive](https://crates.io/crates/serde_derive/1.0.229) | 1.0.229 | MIT OR Apache-2.0 |
| [serde_json](https://crates.io/crates/serde_json/1.0.154) | 1.0.154 | MIT OR Apache-2.0 |
| [shlex](https://crates.io/crates/shlex/2.0.1) | 2.0.1 | MIT OR Apache-2.0 |
| [simd-adler32](https://crates.io/crates/simd-adler32/0.3.10) | 0.3.10 | MIT |
| [simd_cesu8](https://crates.io/crates/simd_cesu8/1.2.1) | 1.2.1 | Apache-2.0 OR MIT |
| [simdutf8](https://crates.io/crates/simdutf8/0.1.5) | 0.1.5 | MIT OR Apache-2.0 |
| [slab](https://crates.io/crates/slab/0.4.12) | 0.4.12 | MIT |
| [smallvec](https://crates.io/crates/smallvec/1.16.7) | 1.16.7 | MIT OR Apache-2.0 |
| [symphonia](https://crates.io/crates/symphonia/0.6.1) | 0.6.1 | MPL-2.0 |
| [symphonia-bundle-mp3](https://crates.io/crates/symphonia-bundle-mp3/0.6.1) | 0.6.1 | MPL-2.0 |
| [symphonia-core](https://crates.io/crates/symphonia-core/0.6.1) | 0.6.1 | MPL-2.0 |
| [symphonia-metadata](https://crates.io/crates/symphonia-metadata/0.6.1) | 0.6.1 | MPL-2.0 |
| [syn](https://crates.io/crates/syn/2.0.119) | 2.0.119 | MIT OR Apache-2.0 |
| [syn](https://crates.io/crates/syn/3.0.9) | 3.0.9 | MIT OR Apache-2.0 |
| [thiserror](https://crates.io/crates/thiserror/1.0.69) | 1.0.69 | MIT OR Apache-2.0 |
| [thiserror](https://crates.io/crates/thiserror/2.0.27) | 2.0.27 | MIT OR Apache-2.0 |
| [thiserror-impl](https://crates.io/crates/thiserror-impl/1.0.69) | 1.0.69 | MIT OR Apache-2.0 |
| [thiserror-impl](https://crates.io/crates/thiserror-impl/2.0.27) | 2.0.27 | MIT OR Apache-2.0 |
| [tokio](https://crates.io/crates/tokio/1.55.1) | 1.55.1 | MIT |
| [toml_datetime](https://crates.io/crates/toml_datetime/1.1.3+spec-1.1.0) | 1.1.3+spec-1.1.0 | MIT OR Apache-2.0 |
| [toml_edit](https://crates.io/crates/toml_edit/0.25.22+spec-1.1.0) | 0.25.22+spec-1.1.0 | MIT OR Apache-2.0 |
| [toml_parser](https://crates.io/crates/toml_parser/1.1.7+spec-1.1.0) | 1.1.7+spec-1.1.0 | MIT OR Apache-2.0 |
| [ttf-parser](https://crates.io/crates/ttf-parser/0.25.1) | 0.25.1 | MIT OR Apache-2.0 |
| [unicode-ident](https://crates.io/crates/unicode-ident/1.0.27) | 1.0.27 | (MIT OR Apache-2.0) AND Unicode-3.0 |
| [wasm-bindgen](https://crates.io/crates/wasm-bindgen/0.2.131) | 0.2.131 | MIT OR Apache-2.0 |
| [wasm-bindgen-macro](https://crates.io/crates/wasm-bindgen-macro/0.2.131) | 0.2.131 | MIT OR Apache-2.0 |
| [wasm-bindgen-macro-support](https://crates.io/crates/wasm-bindgen-macro-support/0.2.131) | 0.2.131 | MIT OR Apache-2.0 |
| [wasm-bindgen-shared](https://crates.io/crates/wasm-bindgen-shared/0.2.131) | 0.2.131 | MIT OR Apache-2.0 |
| [web-sys](https://crates.io/crates/web-sys/0.3.108) | 0.3.108 | MIT OR Apache-2.0 |
| [winapi](https://crates.io/crates/winapi/0.3.9) | 0.3.9 | MIT/Apache-2.0 |
| [winapi-i686-pc-windows-gnu](https://crates.io/crates/winapi-i686-pc-windows-gnu/0.4.0) | 0.4.0 | MIT/Apache-2.0 |
| [winapi-x86_64-pc-windows-gnu](https://crates.io/crates/winapi-x86_64-pc-windows-gnu/0.4.0) | 0.4.0 | MIT/Apache-2.0 |
| [windows](https://crates.io/crates/windows/0.62.2) | 0.62.2 | MIT OR Apache-2.0 |
| [windows-collections](https://crates.io/crates/windows-collections/0.3.2) | 0.3.2 | MIT OR Apache-2.0 |
| [windows-core](https://crates.io/crates/windows-core/0.62.2) | 0.62.2 | MIT OR Apache-2.0 |
| [windows-future](https://crates.io/crates/windows-future/0.3.2) | 0.3.2 | MIT OR Apache-2.0 |
| [windows-implement](https://crates.io/crates/windows-implement/0.60.2) | 0.60.2 | MIT OR Apache-2.0 |
| [windows-interface](https://crates.io/crates/windows-interface/0.59.3) | 0.59.3 | MIT OR Apache-2.0 |
| [windows-link](https://crates.io/crates/windows-link/0.100.0) | 0.100.0 | MIT OR Apache-2.0 |
| [windows-link](https://crates.io/crates/windows-link/0.2.1) | 0.2.1 | MIT OR Apache-2.0 |
| [windows-numerics](https://crates.io/crates/windows-numerics/0.3.1) | 0.3.1 | MIT OR Apache-2.0 |
| [windows-result](https://crates.io/crates/windows-result/0.4.1) | 0.4.1 | MIT OR Apache-2.0 |
| [windows-strings](https://crates.io/crates/windows-strings/0.5.1) | 0.5.1 | MIT OR Apache-2.0 |
| [windows-threading](https://crates.io/crates/windows-threading/0.2.1) | 0.2.1 | MIT OR Apache-2.0 |
| [winnow](https://crates.io/crates/winnow/1.0.5) | 1.0.5 | MIT |
| [zlib-rs](https://crates.io/crates/zlib-rs/0.6.8) | 0.6.8 | Zlib |
| [zmij](https://crates.io/crates/zmij/1.0.23) | 1.0.23 | MIT |

## Symphonia (MP3 decoder)

`symphonia`, `symphonia-bundle-mp3`, `symphonia-core` and `symphonia-metadata` are under the
Mozilla Public License 2.0. Their sources carry no "Incompatible With Secondary Licenses"
notice, so section 3.3 of the MPL allows combining them with GPL-3.0-or-later code. The files
themselves stay under the MPL: whoever ships a binary has to say where their source is, also
if it was changed. h4r uses them unchanged from crates.io.

On Linux `cpal` links to the system's `libasound` (ALSA, LGPL-2.1-or-later), which is not
shipped with h4r.

## Embedded material and distribution notices

Macroquad embeds `ProggyClean.ttf`, by Tristan Grimmer. The
[official Proggy fonts project](https://github.com/bluescan/proggyfonts)
publishes the original fonts under MIT. Example assets shipped in dependency
source archives are not automatically part of h4r binaries.

This table is an inventory, not a complete distribution notice bundle. When
shipping binaries or vendored dependency sources, include the applicable
upstream copyright notices and license texts, including embedded material,
and satisfy GPLv3 source-distribution requirements for the build being shipped.

Some crate archives (`malloc_buf`, `quad-rand`, `ndk-sys`, the two Windows
import-library packages, `dasp_sample`, `block2`, `dispatch2`, and the `objc2`, `jni` and `ndk` families) declare licenses in Cargo metadata but omit a separate
license file. Resolve the corresponding upstream notices when preparing a
binary distribution; their permissive metadata is not itself a notice bundle.

## Compatibility references

- [GNU license list](https://www.gnu.org/licenses/license-list.en.html)
- [Apache Software Foundation: Apache 2.0 and GPLv3 compatibility](https://apache.org/licenses/GPL-compatibility.html)

This review checks declared dependency terms and packaged license material.
It does not certify the provenance of every upstream source line or replace
an assessment of the original game and its reverse engineering.
