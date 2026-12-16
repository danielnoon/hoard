package dev.beaw.hoard.ui.viewer

import android.content.SharedPreferences
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Whether the details are open, kept by the app (docs/design/android-screens.md, "Details"). */
class DetailsOpenStoreTest {
    @Test
    fun a_new_install_has_them_closed() {
        assertFalse(MemoryDetailsOpenStore().open.value)
        assertFalse(PreferencesDetailsOpenStore(FakePreferences()).open.value)
    }

    @Test
    fun the_choice_is_what_every_viewer_reads_next() {
        val store = MemoryDetailsOpenStore()
        store.set(true)
        assertTrue(store.open.value)
    }

    @Test
    fun it_is_kept_in_the_preferences_and_read_back_by_a_new_store() {
        val file = FakePreferences()
        val store = PreferencesDetailsOpenStore(file)
        store.set(true)
        assertTrue(store.open.value)
        // The file and the key it is kept under: the tile size's file.
        assertEquals("view", PreferencesDetailsOpenStore.FILE)
        assertEquals(true, file.values["details-open"])
        assertTrue(PreferencesDetailsOpenStore(file).open.value)
        store.set(false)
        assertFalse(PreferencesDetailsOpenStore(file).open.value)
    }
}

/** A `SharedPreferences` in memory, of booleans only; the repeat store's test uses it too. */
internal class FakePreferences : SharedPreferences {
    val values = HashMap<String, Boolean>()

    override fun getBoolean(key: String, defValue: Boolean): Boolean = values[key] ?: defValue

    override fun edit(): SharedPreferences.Editor = object : SharedPreferences.Editor {
        private val pending = HashMap<String, Boolean>()
        override fun putBoolean(key: String, value: Boolean) = apply { pending[key] = value }
        override fun apply() = values.putAll(pending)
        override fun commit(): Boolean = true.also { apply() }
        override fun putString(key: String, value: String?) = this
        override fun putStringSet(key: String, values: MutableSet<String>?) = this
        override fun putInt(key: String, value: Int) = this
        override fun putLong(key: String, value: Long) = this
        override fun putFloat(key: String, value: Float) = this
        override fun remove(key: String) = this
        override fun clear() = this
    }

    override fun getAll(): MutableMap<String, *> = values
    override fun getString(key: String, defValue: String?) = defValue
    override fun getStringSet(key: String, defValues: MutableSet<String>?): MutableSet<String>? = defValues
    override fun getInt(key: String, defValue: Int) = defValue
    override fun getLong(key: String, defValue: Long) = defValue
    override fun getFloat(key: String, defValue: Float) = defValue
    override fun contains(key: String) = key in values
    override fun registerOnSharedPreferenceChangeListener(listener: SharedPreferences.OnSharedPreferenceChangeListener) = Unit
    override fun unregisterOnSharedPreferenceChangeListener(listener: SharedPreferences.OnSharedPreferenceChangeListener) = Unit
}
