package dev.beaw.hoard.ui.grid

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
}
