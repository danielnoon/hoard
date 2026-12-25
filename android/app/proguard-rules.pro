# What R8 cannot see the use of (docs/design/android.md, "Building the core in").
# The JNA AAR ships no rules of its own. kotlinx.serialization and zxing-cpp ship theirs.

# JNA's native code (libjnidispatch.so) looks its own classes and members up by name
# over JNI (its FAQ).
-dontwarn java.awt.*
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { public *; }

# The generated UniFFI bindings. JNA reflects on their Structure fields (by the names
# @Structure.FieldOrder lists), binds the `external` functions Native.register is given to
# hoard-core's symbols by name, and calls a Callback's single method from native code.
-keep class dev.beaw.hoard.core.** extends com.sun.jna.** { *; }
-keep class * implements com.sun.jna.Callback { *; }
-keepclasseswithmembernames class dev.beaw.hoard.core.** { native <methods>; }

# Navigation 3 saves a key's class name with the back stack and restores it with
# Class.forName, so a name R8 chose would differ after an update.
-keepnames class * implements androidx.navigation3.runtime.NavKey

# Saved instance state also names, by class, every Parcelable in it (Compose's snapshot
# state among them) and every enum or other Serializable saved as itself. Of those, the
# savers the app uses save the bottom sheet's and the navigation bar's values.
# No install over the app has been seen to keep that state (docs/design/android.md).
-keepnames class * implements android.os.Parcelable
-keepnames class androidx.compose.material3.SheetValue
-keepnames class androidx.compose.material3.adaptive.navigationsuite.NavigationSuiteScaffoldValue
