package dev.beaw.hoard.ui.viewer

import android.content.SharedPreferences
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/**
 * Whether a video or a sound starts again at its end, which belongs to the app on this device:
 * off in a new install, then as last chosen (docs/design/android-screens.md, "The menu").
 */
interface RepeatStore {
    val on: StateFlow<Boolean>

    /** Turns it on or off, and keeps it. */
    fun set(on: Boolean)
}

/** The choice held in memory only, for tests. */
class MemoryRepeatStore(initial: Boolean = false) : RepeatStore {
    private val state = MutableStateFlow(initial)
    override val on: StateFlow<Boolean> = state

    override fun set(on: Boolean) {
        state.value = on
    }
}

/** The choice kept in the app's `SharedPreferences` file `view`, key `repeat`: off until set. */
class PreferencesRepeatStore(private val preferences: SharedPreferences) : RepeatStore {
    private val state = MutableStateFlow(preferences.getBoolean(KEY, false))
    override val on: StateFlow<Boolean> = state

    override fun set(on: Boolean) {
        state.value = on
        preferences.edit().putBoolean(KEY, on).apply()
    }

    companion object {
        /** The preferences file's name: the tile size's and the details' too. */
        const val FILE = "view"
        const val KEY = "repeat"
    }
}
