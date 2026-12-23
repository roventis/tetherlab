#!/usr/bin/env bash
# Build ONE universal TETHERLAB APK (arm64-v8a + x86_64), minSdk 21,
# targetSdk 35. Rust + Slint cdylib packaged the STANDARD way: Gradle +
# AGP with a real MainActivity dex (extends NativeActivity).
# v0.1.29/v0.1.30 hand-rolled aapt2+zip packaging shipped NO classes.dex
# and no android:hasCode="false" - "App not installed as package appears
# to be invalid" on the owner iQOO (Android 16). AGP removes that class.
# Requires: JDK 17, SDK platform/build-tools 35, NDK r30 (Skia prebuilt needs r30+ C++ stdlib; r27 crashes at startup), rustup targets.
set -euo pipefail
cd "$(dirname "$0")"
: "${JAVA_HOME:?}"; : "${ANDROID_HOME:?}"; : "${ANDROID_NDK_ROOT:?}"
export ANDROID_NDK="$ANDROID_NDK_ROOT"
export PATH="$JAVA_HOME/bin:$HOME/.cargo/bin:$PATH"
BT="$ANDROID_HOME/build-tools/35.0.0"
NDK_BIN="$ANDROID_NDK_ROOT/toolchains/llvm/prebuilt/linux-x86_64/bin"
API=21; VERSION=0.1.38
OUT="${1:-dist}"; mkdir -p "$OUT" build
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$HOME/workspace/.cargo-target-android}"
JNI=gradle-project/app/build/jniLibs
rm -rf "$JNI"; mkdir -p "$JNI"
build_abi() {
  local target="$1" abi="$2" cc="$3"
  echo "== $abi ($target)"
  local var="CARGO_TARGET_$(echo "$target" | tr 'a-z-' 'A-Z_')_LINKER"
  env RUSTFLAGS="-C link-arg=-Wl,-z,max-page-size=16384" \
    CC="$NDK_BIN/${cc}${API}-clang" CXX="$NDK_BIN/${cc}${API}-clang++" \
    AR="$NDK_BIN/llvm-ar" RANLIB="$NDK_BIN/llvm-ranlib" \
    "$var=$NDK_BIN/${cc}${API}-clang" \
    cargo build --release --lib -j2 --target "$target"
  mkdir -p "$JNI/$abi"
  cp "$CARGO_TARGET_DIR/$target/release/libtetherlab_android.so" "$JNI/$abi/"
  "$NDK_BIN/llvm-strip" "$JNI/$abi/libtetherlab_android.so" || true
  "$NDK_BIN/llvm-readelf" -l "$JNI/$abi/libtetherlab_android.so" | grep LOAD
}
build_abi aarch64-linux-android arm64-v8a aarch64-linux-android
build_abi x86_64-linux-android x86_64 x86_64-linux-android
if [ ! -f build/dev.keystore ]; then
  keytool -genkeypair -keystore build/dev.keystore -alias tetherlab-dev \
    -keyalg RSA -keysize 2048 -validity 10000 \
    -storepass tetherlab-dev -keypass tetherlab-dev \
    -dname "CN=TETHERLAB Dev, O=Roventis Technologies, C=IN" >/dev/null 2>&1
fi
# Standard SDK packaging pipeline (same tools AGP drives): javac ->
# d8 classes.dex -> aapt2 link -> zipalign -> apksigner. Gradle project
# in gradle-project/ mirrors this for Android Studio; Gradle daemon
# does not run reliably in the build VM, so the script uses SDK tools.
mkdir -p build/classes build/dex build/apk
rm -rf build/classes build/dex; mkdir -p build/classes build/dex
"$JAVA_HOME/bin/javac" -source 17 -target 17 \
  -cp "$ANDROID_HOME/platforms/android-35/android.jar" -d build/classes \
  gradle-project/app/src/main/java/com/roventis/tetherlab/*.java
"$BT/d8" --min-api 21 --lib "$ANDROID_HOME/platforms/android-35/android.jar" \
  --output build/dex build/classes/com/roventis/tetherlab/*.class
"$BT/aapt2" compile --dir android/res -o build/res.zip
"$BT/aapt2" link -o build/unsigned.apk -I "$ANDROID_HOME/platforms/android-35/android.jar" \
  --manifest android/AndroidManifest.xml --min-sdk-version 21 --target-sdk-version 35 \
  build/res.zip
rm -rf build/apk/lib build/apk/classes.dex
mkdir -p build/apk/lib
cp -r "$JNI"/* build/apk/lib/
cp build/dex/classes.dex build/apk/
(cd build/apk && zip -q -9 -r ../unsigned.apk classes.dex lib)
"$BT/zipalign" -f -p 4 build/unsigned.apk build/aligned.apk
"$BT/apksigner" sign --ks build/dev.keystore --ks-pass pass:tetherlab-dev \
  --key-pass pass:tetherlab-dev --out "$OUT/TETHERLAB-Android-v$VERSION.apk" build/aligned.apk
"$BT/apksigner" verify --verbose --print-certs "$OUT/TETHERLAB-Android-v$VERSION.apk"
"$BT/zipalign" -c -p 4 "$OUT/TETHERLAB-Android-v$VERSION.apk"
"$BT/aapt2" dump badging "$OUT/TETHERLAB-Android-v$VERSION.apk" | sed -n "1,8p"
unzip -lv "$OUT/TETHERLAB-Android-v$VERSION.apk"
unzip -t "$OUT/TETHERLAB-Android-v$VERSION.apk" | tail -1
ls -lh "$OUT/TETHERLAB-Android-v$VERSION.apk"; sha256sum "$OUT/TETHERLAB-Android-v$VERSION.apk"
