package dev.beaw.hoard.ui.viewer

import android.content.SharedPreferences
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/**
 * Whether the details are open, which belongs to the app on this phone: it holds from item to
 * item and from one visit to the next (docs/design/android-screens.md, "Details").
 */
interface DetailsOpenStore {
    val open: StateFlow<Boolean>

    /** Sets whether they are open, and keeps it. */
    fun set(open: Boolean)
}

/** The state held in memory only, for tests. */
class MemoryDetailsOpenStore(initial: Boolean = false) : DetailsOpenStore {
    private val state = MutableStateFlow(initial)
    override val open: StateFlow<Boolean> = state

    override fun set(open: Boolean) {
        state.value = open
    }
}

/** The state kept in the app's `SharedPreferences` file `view`, key `details-open`: closed until set. */
class PreferencesDetailsOpenStore(private val preferences: SharedPreferences) : DetailsOpenStore {
    private val state = MutableStateFlow(preferences.getBoolean(KEY, false))
    override val open: StateFlow<Boolean> = state

    override fun set(open: Boolean) {
        state.value = open
        preferences.edit().putBoolean(KEY, open).apply()
    }

    companion object {
        /** The preferences file's name: the tile size's too. */
        const val FILE = "view"
        const val KEY = "details-open"
    }
}
