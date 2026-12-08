# Android app

The Android Gradle project, beside the Cargo workspace. It builds `hoard-core` into the
app with two plain Gradle tasks and no third-party plugin.

```bash
cd android && ./gradlew assembleDebug
```

The APK is `app/build/outputs/apk/debug/app-debug.apk`. The toolchain it needs (JDK,
Android SDK and NDK, the Rust Android target, cargo-ndk) is in
[`docs/design/tooling.md`](../docs/design/tooling.md#android-toolchain).
`cargo xtask android` builds the same APK and checks its native libraries for 16 KB
page size.

Design: [`docs/design/android.md`](../docs/design/android.md).
