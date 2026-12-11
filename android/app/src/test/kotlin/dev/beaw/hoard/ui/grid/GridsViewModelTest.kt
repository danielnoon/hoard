package dev.beaw.hoard.ui.grid

import dev.beaw.hoard.core.ConnectionEnd
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.core.ShellConnection
import dev.beaw.hoard.testing.CannedHttp
import dev.beaw.hoard.testing.MemorySecrets
import java.nio.file.Files
import org.junit.Assert.assertEquals
import org.junit.Test

/** The grids' registry: when it starts over, and what it keeps. */
class GridsViewModelTest {
    private val core = HoardCore(CannedHttp(), MemorySecrets(), Files.createTempDirectory("hoard-grids-test").toString(), null)
    private val grids = GridsViewModel(core)
    private val ended = ShellConnection.Ended(ConnectionEnd.DeviceRevoked)

    @Test
    fun it_starts_over_when_only_connecting_is_seen_after_ended() {
        grids.follow("a", ShellConnection.Connected)
        grids.follow("a", ended)
        assertEquals(0, grids.generation)
        // The frame was off screen while pairing: it sees Connecting only.
        grids.follow("a", ShellConnection.Connecting)
        assertEquals(1, grids.generation)
        grids.follow("a", ShellConnection.Connected)
        assertEquals(1, grids.generation)
    }

    @Test
    fun another_library_or_a_first_sighting_does_not_start_over() {
        grids.follow("a", ShellConnection.Connecting)
        assertEquals(0, grids.generation)
        grids.follow("a", ended)
        grids.follow("b", ShellConnection.Connected)
        assertEquals(0, grids.generation)
    }

    @Test
    fun starting_over_keeps_the_places_retained() {
        val places = setOf<Place>(Place.All, Place.Collection(3))
        grids.retain(places)
        grids.startOver()
        assertEquals(places, grids.kept)
        assertEquals(1, grids.generation)
    }
}
