// The only four Gradle plugins in the build. Kotlin support is built into the Android
// plugin; declaring the Compose compiler plugin at a Kotlin version selects that Kotlin,
// and the serialization plugin, for Navigation 3's saved back stack, matches it.
// AboutLibraries' Android plugin lists the dependencies for the open-source licences.
// Versions: docs/design/dependencies.md.
plugins {
    id("com.android.application") version "9.5.3" apply false
    id("org.jetbrains.kotlin.plugin.compose") version "2.4.21" apply false
    id("org.jetbrains.kotlin.plugin.serialization") version "2.4.21" apply false
    id("com.mikepenz.aboutlibraries.plugin.android") version "15.3.0" apply false
}
