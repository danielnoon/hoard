package dev.beaw.hoard.ui.grid

import android.content.SharedPreferences
import org.junit.Assert.assertEquals
import org.junit.Test

/** The app's tile size (docs/design/android-screens.md, "View options"). */
class TileSizeStoreTest {
    @Test
    fun a_new_install_starts_at_medium() {
        assertEquals(TileSize.Medium, MemoryTileSizeStore().size.value)
        assertEquals(TileSize.Medium, tileSizeOf(null))
    }

    @Test
    fun a_kept_name_is_its_size_and_one_this_build_does_not_know_is_medium() {
        for (size in TileSize.entries) assertEquals(size, tileSizeOf(size.name))
        assertEquals(TileSize.Medium, tileSizeOf("Huge"))
    }

    @Test
    fun choosing_a_size_is_what_every_grid_reads_next() {
        val store = MemoryTileSizeStore()
        store.set(TileSize.ExtraLarge)
        assertEquals(TileSize.ExtraLarge, store.size.value)
    }

    @Test
    fun the_size_is_kept_in_the_preferences_and_read_back_by_a_new_store() {
        val file = FakePreferences()
        val store = PreferencesTileSizeStore(file)
        assertEquals(TileSize.Medium, store.size.value)
        store.set(TileSize.Large)
        assertEquals(TileSize.Large, store.size.value)
        // The key and the name it is kept as.
        assertEquals("Large", file.values["tile-size"])
        assertEquals("view", PreferencesTileSizeStore.FILE)
        assertEquals(TileSize.Large, PreferencesTileSizeStore(file).size.value)
    }
}

/** A `SharedPreferences` in memory, of strings only. */
private class FakePreferences : SharedPreferences {
    val values = HashMap<String, String>()

    override fun getString(key: String, defValue: String?): String? = values[key] ?: defValue

    override fun edit(): SharedPreferences.Editor = object : SharedPreferences.Editor {
        private val pending = HashMap<String, String>()
        override fun putString(key: String, value: String?) = apply { pending[key] = value.orEmpty() }
        override fun apply() = values.putAll(pending)
        override fun commit(): Boolean = true.also { apply() }
        override fun putStringSet(key: String, values: MutableSet<String>?) = this
        override fun putInt(key: String, value: Int) = this
        override fun putLong(key: String, value: Long) = this
        override fun putFloat(key: String, value: Float) = this
        override fun putBoolean(key: String, value: Boolean) = this
        override fun remove(key: String) = this
        override fun clear() = this
    }

    override fun getAll(): MutableMap<String, *> = values
    override fun getStringSet(key: String, defValues: MutableSet<String>?): MutableSet<String>? = defValues
    override fun getInt(key: String, defValue: Int) = defValue
    override fun getLong(key: String, defValue: Long) = defValue
    override fun getFloat(key: String, defValue: Float) = defValue
    override fun getBoolean(key: String, defValue: Boolean) = defValue
    override fun contains(key: String) = key in values
    override fun registerOnSharedPreferenceChangeListener(listener: SharedPreferences.OnSharedPreferenceChangeListener) = Unit
    override fun unregisterOnSharedPreferenceChangeListener(listener: SharedPreferences.OnSharedPreferenceChangeListener) = Unit
}
