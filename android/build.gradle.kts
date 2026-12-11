// The only three Gradle plugins in the build. Kotlin support is built into the Android
// plugin; declaring the Compose compiler plugin at a Kotlin version selects that Kotlin,
// and the serialization plugin, for Navigation 3's saved back stack, matches it.
// Versions: docs/design/dependencies.md.
plugins {
    id("com.android.application") version "9.5.3" apply false
    id("org.jetbrains.kotlin.plugin.compose") version "2.4.21" apply false
    id("org.jetbrains.kotlin.plugin.serialization") version "2.4.21" apply false
}
