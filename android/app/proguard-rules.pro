# What R8 cannot see the use of (docs/design/android.md, "Building the core in").
# The JNA AAR ships no rules of its own. kotlinx.serialization and zxing-cpp ship theirs.

# JNA's native code (libjnidispatch.so) looks its own classes and members up by name
# over JNI (its FAQ).
-dontwarn java.awt.*
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { public *; }

# The generated UniFFI bindings. JNA reflects on their Structure fields (by the names
# @Structure.FieldOrder lists), binds the Library objects' `external` functions to
# hoard-core's symbols by name, and calls a Callback's single method from native code.
-keep class dev.beaw.hoard.core.** extends com.sun.jna.** { *; }
-keep class * implements com.sun.jna.Callback { *; }
-keep class dev.beaw.hoard.core.** implements com.sun.jna.Library { *; }
-keepclasseswithmembernames class dev.beaw.hoard.core.** { native <methods>; }

# Navigation 3 saves a key's class name with the back stack and restores it with
# Class.forName, so a name R8 chose would differ after an update.
-keepnames class * implements androidx.navigation3.runtime.NavKey
