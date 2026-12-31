package dev.beaw.hoard.ui.grid

import dev.beaw.hoard.core.GridItem
import dev.beaw.hoard.core.HttpMethod
import dev.beaw.hoard.core.HttpRequest
import dev.beaw.hoard.core.ItemKind
import dev.beaw.hoard.core.Thumbnails
import dev.beaw.hoard.ui.Ask
import dev.beaw.hoard.ui.Asked
import java.util.concurrent.CountDownLatch
import java.util.concurrent.Executors
import java.util.concurrent.TimeUnit
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/** A tile's rules (docs/design/android-screens.md, "Tiles"). */
class TilesTest {
    @Test
    fun the_columns_are_the_tables_for_every_width_and_size() {
        // docs/design/android-screens.md, "Tiles": rows are widths, columns Small to Extra large.
        val table = mapOf(
            360f to listOf(4, 3, 2, 2),
            412f to listOf(5, 4, 3, 2),
            812f to listOf(9, 7, 5, 4),
            920f to listOf(10, 8, 6, 4),
        )
        for ((width, columns) in table) {
            assertEquals("at $width dp", columns, TileSize.entries.map { gridColumns(width, it) })
        }
    }

    @Test
    fun a_grid_narrower_than_a_tile_has_one_column() {
        assertEquals(1, gridColumns(0f, TileSize.ExtraLarge))
        assertEquals(1, gridColumns(100f, TileSize.Large))
    }

    @Test
    fun a_tile_up_to_256_pixels_takes_the_small_thumbnail_and_above_it_the_large() {
        val small = HttpRequest(HttpMethod.GET, "http://x/256", emptyList(), ByteArray(0))
        val large = HttpRequest(HttpMethod.GET, "http://x/512", emptyList(), ByteArray(0))
        val thumbnails = Thumbnails(small, large)
        assertEquals(small, thumbnailRequest(thumbnails, 1))
        assertEquals(small, thumbnailRequest(thumbnails, 256))
        assertEquals(large, thumbnailRequest(thumbnails, 257))
        assertEquals(large, thumbnailRequest(thumbnails, 900))
    }

    private fun item(kind: ItemKind, durationMs: ULong? = null, pages: UInt = 1u) =
        GridItem("id", kind, "t", durationMs, pages, false, false, null, null)

    @Test
    fun a_badge_is_for_a_video_or_sound_with_a_length_an_animation_or_several_pages() {
        assertEquals(TileBadge.Video(5000uL), badgeOf(item(ItemKind.VIDEO, 5000uL)))
        assertEquals(TileBadge.Sound(5000uL), badgeOf(item(ItemKind.AUDIO, 5000uL)))
        assertEquals(TileBadge.Animation, badgeOf(item(ItemKind.ANIMATION)))
        assertEquals(TileBadge.Pages(3u), badgeOf(item(ItemKind.IMAGE, pages = 3u)))
        // Several pages win over no length; a length wins over several pages.
        assertEquals(TileBadge.Pages(2u), badgeOf(item(ItemKind.VIDEO, pages = 2u)))
        assertEquals(TileBadge.Video(1uL), badgeOf(item(ItemKind.VIDEO, 1uL, pages = 2u)))
        assertNull(badgeOf(item(ItemKind.IMAGE)))
        assertNull(badgeOf(item(ItemKind.VIDEO)))
        assertNull(badgeOf(item(ItemKind.OTHER)))
    }

    @Test
    fun a_length_is_minutes_and_seconds_with_hours_from_an_hour() {
        assertEquals("0:00", lengthText(0uL))
        assertEquals("0:05", lengthText(5_999uL))
        assertEquals("1:00", lengthText(60_000uL))
        assertEquals("12:34", lengthText(754_000uL))
        assertEquals("1:02:03", lengthText(3_723_000uL))
        assertEquals("10:00:00", lengthText(36_000_000uL))
    }

    @Test
    fun a_tile_with_no_thumbnail_shows_its_kinds_icon() {
        assertEquals(KindIcon.Image, kindIcon(ItemKind.IMAGE))
        assertEquals(KindIcon.Image, kindIcon(ItemKind.ANIMATION))
        assertEquals(KindIcon.Video, kindIcon(ItemKind.VIDEO))
        assertEquals(KindIcon.Sound, kindIcon(ItemKind.AUDIO))
        assertEquals(KindIcon.Missing, kindIcon(ItemKind.OTHER))
    }

    @Test
    fun a_thumbnail_answered_404_stays_missing_and_others_are_not() {
        val missing = MissingThumbnails()
        assertFalse(missing.isMissing("http://x/a"))
        missing.markMissing("http://x/a")
        assertTrue(missing.isMissing("http://x/a"))
        assertFalse(missing.isMissing("http://x/b"))
    }

    @Test
    fun the_record_of_missing_thumbnails_is_safe_across_threads() {
        val missing = MissingThumbnails()
        val pool = Executors.newFixedThreadPool(8)
        try {
            val done = CountDownLatch(8)
            repeat(8) { thread ->
                pool.execute {
                    repeat(500) { missing.markMissing("http://x/$thread/$it") }
                    done.countDown()
                }
            }
            assertTrue(done.await(30, TimeUnit.SECONDS))
            for (thread in 0 until 8) for (n in 0 until 500) assertTrue(missing.isMissing("http://x/$thread/$n"))
        } finally {
            pool.shutdownNow()
        }
    }

    @Test
    fun a_screen_reader_says_the_kind_and_the_length_when_it_is_known() {
        assertEquals(TileSpeech.Video(5000uL), speechOf(item(ItemKind.VIDEO, 5000uL)))
        assertEquals(TileSpeech.Video(null), speechOf(item(ItemKind.VIDEO)))
        assertEquals(TileSpeech.Sound(7uL), speechOf(item(ItemKind.AUDIO, 7uL)))
        assertEquals(TileSpeech.Sound(null), speechOf(item(ItemKind.AUDIO, pages = 2u)))
        assertEquals(TileSpeech.Animation, speechOf(item(ItemKind.ANIMATION)))
        assertEquals(TileSpeech.Pages(3u), speechOf(item(ItemKind.IMAGE, pages = 3u)))
        assertEquals(TileSpeech.Plain, speechOf(item(ItemKind.IMAGE)))
        assertEquals(TileSpeech.Plain, speechOf(item(ItemKind.OTHER)))
    }

    @Test
    fun a_thumbnail_that_failed_stays_failed_until_the_reload_count_moves() {
        val failures = ThumbnailFailures()
        val asked = Ask(Asked("http://x/a", listOf("authorization" to "Bearer t")))
        assertFalse(failures.failed("a", asked, 0))
        failures.fail("a", asked, 0)
        assertTrue(failures.failed("a", asked, 0))
        assertFalse(failures.failed("b", asked, 0))
        assertFalse(failures.failed("a", asked, 1))
    }

    @Test
    fun a_thumbnail_that_failed_is_asked_for_again_once_the_core_gives_another_request() {
        val failures = ThumbnailFailures()
        val asked = Ask(Asked("http://x/a", listOf("authorization" to "Bearer t")))
        val bare = Ask(asked.asked.copy(headers = emptyList()), 1)
        failures.fail("a", asked, 0)
        assertFalse(failures.failed("a", bare, 0))
        // Also when the first one comes back.
        assertFalse(failures.failed("a", asked, 0))
    }

    @Test
    fun a_thumbnails_failure_stands_only_for_the_count_it_was_made_at() {
        val failures = ThumbnailFailures()
        val asked = Asked("http://x/a", listOf("authorization" to "Bearer t"))
        failures.fail("a", Ask(asked, 0), 0)
        assertFalse(failures.failed("a", Ask(asked, 1), 0))
        // One reported late is dropped too.
        failures.fail("a", Ask(asked, 0), 0)
        assertFalse(failures.failed("a", Ask(asked, 1), 0))
    }
}
