#!/usr/bin/env bash
# Build ONE universal TETHERLAB APK (arm64-v8a + x86_64),
# minSdk 21 (Android 5.0+). Rust + Slint NativeActivity, no Gradle.
# Requires: JDK 17 (JAVA_HOME), Android SDK build-tools 34 + platform 34
# (ANDROID_HOME), NDK r27 (ANDROID_NDK_ROOT), rustup android targets.
set -euo pipefail
cd "$(dirname "$0")"
: "${JAVA_HOME:?set JAVA_HOME}"; : "${ANDROID_HOME:?set ANDROID_HOME}"; : "${ANDROID_NDK_ROOT:?set ANDROID_NDK_ROOT}"
export ANDROID_NDK="$ANDROID_NDK_ROOT"
export PATH="$JAVA_HOME/bin:$HOME/.cargo/bin:$PATH"
BT="$ANDROID_HOME/build-tools/34.0.0"
NDK_BIN="$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/bin"
API=21
VERSION=0.1.30
OUT="${1:-dist}"; mkdir -p "$OUT" build/apk/lib
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/workspace/.cargo-target-android}"

build_abi() { # rust-target abi clang-prefix
  local target="$1" abi="$2" cc="$3"
  echo "== $abi ($target)"
  local var="CARGO_TARGET_$(echo "$target" | tr 'a-z-' 'A-Z_')_LINKER"
  env RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384" \
    CC="$NDK_BIN/${cc}${API}-clang" CXX="$NDK_BIN/${cc}${API}-clang++" \
    AR="$NDK_BIN/llvm-ar" RANLIB="$NDK_BIN/llvm-ranlib" \
    "$var=$NDK_BIN/${cc}${API}-clang" \
    cargo build --release --lib -j2 --target "$target"
  mkdir -p "build/apk/lib/$abi"
  cp "$CARGO_TARGET_DIR/$target/release/libtetherlab_android.so" "build/apk/lib/$abi/"
  "$NDK_BIN/llvm-strip" "build/apk/lib/$abi/libtetherlab_android.so" || true
}
build_abi aarch64-linux-android arm64-v8a aarch64-linux-android
build_abi x86_64-linux-android x86_64 x86_64-linux-android
# armeabi-v7a NOT included: Slint Android backend renders with Skia and
# no skia prebuilt binary is published for armv7 (404). arm64-v8a covers
# all modern phones (2019+), x86_64 emulators/Chromebooks, minSdk 21.

# Compile resources + link manifest (binary XML) with aapt2.
"$BT/aapt2" compile --dir android/res -o build/res.zip
"$BT/aapt2" link -o build/unsigned.apk -I "$ANDROID_HOME/platforms/android-34/android.jar" \
  --manifest android/AndroidManifest.xml --min-sdk-version $API --target-sdk-version 34 \
  build/res.zip
# Add native libs COMPRESSED (manifest extractNativeLibs=true, installer
# extracts them). v0.1.29 stored libs made a 36MB APK; a truncated/corrupt
# download is the classic "package error / parsing package" cause on
# sideload. Compressed both-ABI APK is ~17MB. resources.arsc stays stored
# + aligned via aapt2/zipalign (Android 11+ requirement).
rm -f build/unsigned.apk.orig
(cd build/apk && zip -q -9 -r ../unsigned.apk lib)
"$BT/zipalign" -f -p 4 build/unsigned.apk build/aligned.apk
"$BT/zipalign" -c -p 4 build/aligned.apk

# Dev signing key (sideload install; not a Play Store key). Generated
# once into build/ (gitignored) if absent.
if [ ! -f build/dev.keystore ]; then
  keytool -genkeypair -keystore build/dev.keystore -alias tetherlab-dev \
    -keyalg RSA -keysize 2048 -validity 10000 \
    -storepass tetherlab-dev -keypass tetherlab-dev \
    -dname "CN=TETHERLAB Dev, O=Roventis Technologies, C=IN" >/dev/null 2>&1
fi
"$BT/apksigner" sign --ks build/dev.keystore --ks-pass pass:tetherlab-dev \
  --key-pass pass:tetherlab-dev --out "$OUT/TETHERLAB-Android-v$VERSION.apk" build/aligned.apk
"$BT/apksigner" verify --verbose "$OUT/TETHERLAB-Android-v$VERSION.apk"
"$BT/zipalign" -c -p 4 "$OUT/TETHERLAB-Android-v$VERSION.apk"
"$BT/aapt2" dump badging "$OUT/TETHERLAB-Android-v$VERSION.apk" > /tmp/badging.txt && head -8 /tmp/badging.txt
unzip -lv "$OUT/TETHERLAB-Android-v$VERSION.apk"
ls -lh "$OUT/TETHERLAB-Android-v$VERSION.apk"
sha256sum "$OUT/TETHERLAB-Android-v$VERSION.apk"
