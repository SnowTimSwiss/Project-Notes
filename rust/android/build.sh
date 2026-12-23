#!/bin/sh
# Baut die Debug-APK. Braucht: Android-SDK (ANDROID_HOME), NDK (ANDROID_NDK_HOME),
# `cargo install cargo-ndk`, `rustup target add aarch64-linux-android x86_64-linux-android`, Gradle 8.14.
set -e
cd "$(dirname "$0")"
cargo ndk -t arm64-v8a -t x86_64 -P 29 -o gradle/app/src/main/jniLibs build --release -p pn-android
cd gradle
gradle --no-daemon assembleDebug
echo "APK: $(pwd)/app/build/outputs/apk/debug/app-debug.apk"
