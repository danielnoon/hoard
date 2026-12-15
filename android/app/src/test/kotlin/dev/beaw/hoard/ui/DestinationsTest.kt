package dev.beaw.hoard.ui

import dev.beaw.hoard.ui.viewer.overlayContentKey
import org.junit.Assert.assertEquals
import org.junit.Assert.assertNotEquals
import org.junit.Test

/** The keys pushed over the viewer: each is its own, though it names what another does. */
class DestinationsTest {
    private val grid = GridRef.OfPlace("all")

    @Test
    fun a_viewer_over_an_equal_viewer_is_a_key_of_its_own() {
        val first = viewerOver(listOf(Library), "lib", grid, 3)
        val second = viewerOver(listOf(Library, first, placeOver(listOf(Library, first), "lib", "tag:1")), "lib", grid, 3)
        assertNotEquals(first, second)
        assertNotEquals(overlayContentKey(first), overlayContentKey(second))
        assertEquals(3L, second.position)
    }

    @Test
    fun a_place_over_an_equal_place_is_a_key_of_its_own() {
        val first = placeOver(listOf(Library), "lib", "tag:1")
        val second = placeOver(listOf(Library, first), "lib", "tag:1")
        assertNotEquals(first, second)
        assertEquals(first.place, second.place)
    }
}
