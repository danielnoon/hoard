package dev.beaw.hoard.ui.viewer

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertTrue
import org.junit.Test

/** Repeat, kept by the app on this device (docs/design/android-screens.md, "The menu"). */
class RepeatStoreTest {
    @Test
    fun a_new_install_has_it_off() {
        assertFalse(MemoryRepeatStore().on.value)
        assertFalse(PreferencesRepeatStore(FakePreferences()).on.value)
    }

    @Test
    fun it_is_kept_in_the_preferences_and_read_back_by_a_new_store() {
        val file = FakePreferences()
        val store = PreferencesRepeatStore(file)
        store.set(true)
        assertTrue(store.on.value)
        // The file and the key: the tile size's and the details' file.
        assertEquals("view", PreferencesRepeatStore.FILE)
        assertEquals(true, file.values["repeat"])
        assertTrue(PreferencesRepeatStore(file).on.value)
        store.set(false)
        assertFalse(PreferencesRepeatStore(file).on.value)
    }
}
