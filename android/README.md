# Android app

The Android Gradle project, beside the Cargo workspace. It builds `hoard-core` into the
app with two plain Gradle tasks and no third-party plugin.

```bash
cd android && ./gradlew assembleDebug
```

The APK is `app/build/outputs/apk/debug/app-debug.apk`. The toolchain it needs (JDK,
Android SDK and NDK, the Rust Android target, cargo-ndk) is in
[`docs/design/tooling.md`](../docs/design/tooling.md#android-toolchain).
`./gradlew assembleRelease` builds the minified, unsigned release APK, and
`./gradlew assembleProfile` the same build signed with the debug key, to run on a phone.
`cargo xtask android` builds the debug and release APKs and checks their native libraries
for 16 KB page size.

Design: [`docs/design/android.md`](../docs/design/android.md).
