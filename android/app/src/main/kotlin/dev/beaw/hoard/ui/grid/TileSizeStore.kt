package dev.beaw.hoard.ui.grid

import android.content.SharedPreferences
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow

/**
 * The tile size, which belongs to the app on this phone and holds for every place and library
 * (docs/design/android-screens.md, "View options"). Every grid reads [size].
 */
interface TileSizeStore {
    val size: StateFlow<TileSize>

    /** Sets the size, and keeps it. */
    fun set(size: TileSize)
}

/** The size kept under [name]: Medium for none, and for one this build does not know. */
fun tileSizeOf(name: String?): TileSize = TileSize.entries.firstOrNull { it.name == name } ?: TileSize.Medium

/** The size held in memory only, for tests. */
class MemoryTileSizeStore(initial: TileSize = TileSize.Medium) : TileSizeStore {
    private val state = MutableStateFlow(initial)
    override val size: StateFlow<TileSize> = state

    override fun set(size: TileSize) {
        state.value = size
    }
}

/** The size kept in the app's `SharedPreferences` file `view`, key `tile-size`. */
class PreferencesTileSizeStore(private val preferences: SharedPreferences) : TileSizeStore {
    private val state = MutableStateFlow(tileSizeOf(preferences.getString(KEY, null)))
    override val size: StateFlow<TileSize> = state

    override fun set(size: TileSize) {
        state.value = size
        preferences.edit().putString(KEY, size.name).apply()
    }

    companion object {
        /** The preferences file's name. */
        const val FILE = "view"
        private const val KEY = "tile-size"
    }
}
