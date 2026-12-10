// Each screen's key on Navigation 3's back stack, saved with it by serialization
// (docs/design/android.md, "The app's structure").
package dev.beaw.hoard.ui

import androidx.navigation3.runtime.NavKey
import kotlinx.serialization.Serializable

/** The first pairing screen, shown while no library is paired. */
@Serializable
data object FirstPairing : NavKey

/** The active library. */
@Serializable
data object Library : NavKey
