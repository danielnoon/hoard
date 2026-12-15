package dev.beaw.hoard.ui.viewer

import androidx.compose.ui.geometry.Rect
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Test

/** What the grid's tiles tell the viewer, kept only while each tile is composed. */
class TileSpotsTest {
    private val bounds = Rect(0f, 0f, 10f, 10f)
    private val thumbnail = LoadedThumbnail(null, 256, 192)

    @Test
    fun a_tile_leaving_composition_takes_its_spot_and_its_thumbnail_with_it() {
        val spots = TileSpots()
        val tile = Any()
        spots.place("a", tile, bounds)
        spots.loaded("a", tile, thumbnail)
        assertEquals(thumbnail, spots.thumbnail("a"))
        spots.remove("a", tile)
        assertNull(spots.spot("a"))
        assertNull(spots.thumbnail("a"))
    }

    @Test
    fun an_old_tile_leaving_after_a_new_one_told_forgets_nothing() {
        val spots = TileSpots()
        val old = Any()
        val new = Any()
        spots.place("a", old, bounds)
        spots.loaded("a", old, thumbnail)
        spots.place("a", new, bounds)
        spots.loaded("a", new, thumbnail)
        spots.remove("a", old)
        assertEquals(bounds, spots.spot("a")?.bounds)
        assertEquals(thumbnail, spots.thumbnail("a"))
    }
}
