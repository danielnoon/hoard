package dev.beaw.hoard.ui.viewer

import dev.beaw.hoard.ui.Ask
import dev.beaw.hoard.ui.asked
import dev.beaw.hoard.core.GridFailure
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.HttpHeader
import dev.beaw.hoard.core.HttpRequest
import dev.beaw.hoard.core.ItemKind
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.core.ViewerFile
import dev.beaw.hoard.core.ViewerItem
import dev.beaw.hoard.core.ViewerOriginal
import dev.beaw.hoard.core.ViewerState
import dev.beaw.hoard.core.ViewerStatus
import dev.beaw.hoard.testing.CannedHttp
import dev.beaw.hoard.testing.MemorySecrets
import dev.beaw.hoard.ui.grid.GridLogic
import dev.beaw.hoard.ui.grid.GridReason
import java.nio.file.Files
import java.text.NumberFormat
import java.util.Locale
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.toList
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The viewer's rules (docs/design/android-screens.md, "The viewer" and "The viewer's states"),
 * and its logic over the real core with canned HTTP. Nothing waits a fixed time: each test
 * waits for the state it checks, and the bound only turns a hang into a failure.
 */
class ViewerLogicTest {
    // --- The rules ---

    private val request = HttpRequest(dev.beaw.hoard.core.HttpMethod.GET, "http://x/f", emptyList(), ByteArray(0))

    private fun file(name: String? = "a.png", type: String? = "PNG", size: ULong = 10uL) =
        ViewerFile(request, name, "image/png", type, size, 10u, 10u, null)

    private fun item(kind: ItemKind = ItemKind.IMAGE, title: String? = "Hands", file: ViewerFile? = file()) =
        ViewerItem("id", kind, title, null, file, emptyList(), null, null, true, false, false)

    private fun state(
        item: ViewerItem? = item(),
        status: ViewerStatus = ViewerStatus.Ready,
        position: ULong? = 11uL,
        count: ULong? = 1204uL,
        tile: ULong? = 14uL,
        hasNext: Boolean = true,
    ) = ViewerState(position, count, tile, tile, position != 0uL, hasNext, item, status, null)

    @Test
    fun the_title_is_the_items_title_else_its_file_name_else_nothing() {
        assertEquals("Hands", viewerTitle(item()))
        assertEquals("a.png", viewerTitle(item(title = null)))
        assertEquals("", viewerTitle(item(title = null, file = null)))
        assertEquals("", viewerTitle(null))
    }

    private val us = NumberFormat.getInstance(Locale.US)
    private val line = { a: String, b: String -> "$a of $b" }

    @Test
    fun the_position_line_counts_from_one_and_groups_by_the_locale() {
        assertEquals("12 of 1,204", positionLine(state(), us::format, line))
        assertEquals("12 of 1.204", positionLine(state(), NumberFormat.getInstance(Locale.GERMANY)::format, line))
    }

    @Test
    fun one_item_or_a_count_not_known_has_no_position_line() {
        assertNull(positionLine(state(count = null), us::format, line))
        assertNull(positionLine(state(position = 0uL, count = 1uL), us::format, line))
        assertNull(positionLine(state(position = null, count = null), us::format, line))
    }

    @Test
    fun a_stream_that_failed_is_forgotten_once_another_item_shows_and_a_file_that_cannot_play_is_kept() {
        val stream = "a" to PlayFailure.Stream
        assertEquals(stream, keptPlayFailure(stream, "a"))
        assertNull(keptPlayFailure(stream, "b"))
        assertNull(keptPlayFailure(stream, null))
        val cannot = "a" to PlayFailure.CannotPlay("AV1")
        assertEquals(cannot, keptPlayFailure(cannot, "b"))
        val cannotDecode = "a" to PlayFailure.CannotDecode("VP9")
        assertEquals(cannotDecode, keptPlayFailure(cannotDecode, "b"))
        assertNull(keptPlayFailure(null, "a"))
    }

    @Test
    fun a_frames_shape_is_the_one_the_player_reports_with_its_pixel_shape() {
        assertEquals(16f / 9f, videoAspect(1920, 1080, 1f)!!, 0.0001f)
        assertEquals(9f / 16f, videoAspect(1080, 1920, 1f)!!, 0.0001f)
        assertEquals(2f, videoAspect(1000, 1000, 2f)!!, 0.0001f)
        assertEquals(16f / 9f, videoAspect(1920, 1080, 0f)!!, 0.0001f)
        assertNull(videoAspect(0, 1080, 1f))
        assertNull(videoAspect(1920, 0, 1f))
    }

    @Test
    fun only_media_shrinks_into_its_tile_and_a_state_page_or_a_zoomed_picture_fades() {
        val file = file()
        assertTrue(shrinksIntoTile(ViewerPage.Waiting, zoomed = false))
        assertTrue(shrinksIntoTile(ViewerPage.Picture(file, animated = false), zoomed = false))
        assertTrue(shrinksIntoTile(ViewerPage.Video(file), zoomed = false))
        assertTrue(shrinksIntoTile(ViewerPage.Sound(file, null), zoomed = false))
        assertTrue(shrinksIntoTile(ViewerPage.SoundOfVideo(file), zoomed = false))
        assertTrue(shrinksIntoTile(null, zoomed = false))
        assertFalse(shrinksIntoTile(ViewerPage.Picture(file, animated = false), zoomed = true))
        assertFalse(shrinksIntoTile(ViewerPage.Failed(GridReason.NoAnswer, true), zoomed = false))
        assertFalse(shrinksIntoTile(ViewerPage.CannotPlay(video = true, format = "VP9", decodingFailed = true), zoomed = false))
        assertFalse(shrinksIntoTile(ViewerPage.CannotDecode("AVIF"), zoomed = false))
        assertFalse(shrinksIntoTile(ViewerPage.Gone(hasNext = false), zoomed = false))
    }

    @Test
    fun the_ring_shows_only_after_more_than_a_second() {
        assertFalse(ringShown(0))
        assertFalse(ringShown(RING_AFTER_MS))
        assertTrue(ringShown(RING_AFTER_MS + 1))
    }

    @Test
    fun a_picture_waits_for_its_file_then_shows_it() {
        assertEquals(ViewerPage.Waiting, viewerPage(state(item = null, status = ViewerStatus.Loading), null))
        assertEquals(ViewerPage.Waiting, viewerPage(state(item = item(file = null), status = ViewerStatus.Loading), null))
        assertEquals(ViewerPage.Picture(file(), false), viewerPage(state(), null))
        assertEquals(ViewerPage.Picture(file(), true), viewerPage(state(item = item(ItemKind.ANIMATION)), null))
    }

    @Test
    fun a_picture_that_cannot_be_decoded_names_its_format_and_one_not_fetched_can_try_again() {
        assertEquals(ViewerPage.CannotDecode("PNG"), viewerPage(state(), ImageFailure.Decode))
        assertEquals(ViewerPage.CannotDecode(null), viewerPage(state(item = item(file = file(type = null))), ImageFailure.Decode))
        assertEquals(ViewerPage.Failed(GridReason.NoAnswer, true), viewerPage(state(), ImageFailure.Fetch))
    }

    @Test
    fun a_video_or_a_sound_plays_once_its_file_is_known_and_another_file_cannot_be_shown() {
        assertEquals(ViewerPage.Video(file()), viewerPage(state(item = item(ItemKind.VIDEO)), null))
        assertEquals(ViewerPage.Sound(file(), null), viewerPage(state(item = item(ItemKind.AUDIO)), null))
        assertEquals(ViewerPage.Waiting, viewerPage(state(item = item(ItemKind.AUDIO, file = null), status = ViewerStatus.Loading), null))
        assertEquals(
            ViewerPage.CannotDecode("PDF"),
            viewerPage(state(item = item(ItemKind.OTHER, file = file("a.pdf", "PDF", 2048uL))), null),
        )
        assertEquals(ViewerPage.Waiting, viewerPage(state(item = item(ItemKind.OTHER, file = null), status = ViewerStatus.Loading), null))
    }

    @Test
    fun only_an_item_with_an_original_offers_to_open_it() {
        val original = ViewerOriginal(request, "a.jxl", "image/jxl", "JPEG XL", 10uL)
        assertTrue(offersOriginal(item().copy(original = original)))
        assertFalse(offersOriginal(item()))
        assertFalse(offersOriginal(null))
    }

    private fun at(url: String, token: Boolean) = HttpRequest(
        dev.beaw.hoard.core.HttpMethod.GET,
        url,
        if (token) listOf(HttpHeader("authorization", "Bearer t")) else emptyList(),
        ByteArray(0),
    )

    private val path = "/api/items/id/files/one"
    private val refused = ToFetch.Not(FetchFailure.Refused)

    private fun fileAt(request: HttpRequest) = item(file = file().copy(request = request))

    @Test
    fun a_fetch_waits_for_its_own_files_request_with_the_token() {
        val bare = fileAt(at("http://a$path", token = false))
        assertNull(toFetch(state(item = bare), "id", Which.Shown, path))
        // At another address it is the same file.
        val request = at("http://b$path", token = true)
        assertEquals(ToFetch.With(request), toFetch(state(item = fileAt(request)), "id", Which.Shown, path))
        // Another item shown for a moment, none, or the item not yet read: it keeps waiting.
        assertNull(toFetch(state(item = fileAt(request)), "other", Which.Shown, path))
        assertNull(toFetch(state(item = null, status = ViewerStatus.Loading), "id", Which.Shown, path))
        val unread = item(file = null).copy(trashed = null)
        assertNull(toFetch(state(item = unread, status = ViewerStatus.Loading), "id", Which.Shown, path))
    }

    @Test
    fun a_fetch_of_an_item_shown_trashed_or_gone_is_refused() {
        val trashed = item(file = null).copy(trashed = true)
        assertEquals(refused, toFetch(state(item = trashed, status = ViewerStatus.Trashed), "id", Which.Shown, path))
        val kept = fileAt(at("http://a$path", token = true))
        assertEquals(refused, toFetch(state(item = kept, status = ViewerStatus.Gone), "id", Which.Shown, path))
    }

    @Test
    fun a_fetch_of_a_file_the_item_no_longer_has_is_refused() {
        for (token in listOf(true, false)) {
            val other = fileAt(at("http://a/api/items/id/files/two", token))
            assertEquals(refused, toFetch(state(item = other), "id", Which.Shown, path))
        }
        // Read again, and its original is gone.
        assertEquals(refused, toFetch(state(item = item()), "id", Which.Original, path))
    }

    @Test
    fun a_failed_read_and_a_gone_item_have_their_pages() {
        assertEquals(
            ViewerPage.Failed(GridReason.NoAnswer, true),
            viewerPage(state(status = ViewerStatus.Failed(GridFailure.NoAnswer, true)), null),
        )
        assertEquals(ViewerPage.Gone(true), viewerPage(state(status = ViewerStatus.Gone), null))
        assertEquals(ViewerPage.Gone(false), viewerPage(state(status = ViewerStatus.Gone, hasNext = false), ImageFailure.Decode))
        // One in the Trash is shown the same.
        assertEquals(ViewerPage.Gone(true), viewerPage(state(status = ViewerStatus.Trashed), null))
        assertEquals(ViewerPage.Gone(false), viewerPage(state(status = ViewerStatus.Trashed, hasNext = false), null))
    }

    @Test
    fun only_a_decoder_that_cannot_read_the_format_is_the_cant_show_page() {
        assertEquals(ImageFailure.Decode, imageFailure(ImageError.CannotRead))
        assertEquals(ImageFailure.Fetch, imageFailure(ImageError.SourceIncomplete))
        assertEquals(ImageFailure.Fetch, imageFailure(ImageError.Network))
        assertEquals(ImageFailure.Fetch, imageFailure(ImageError.Unknown))
    }

    @Test
    fun an_empty_or_gone_grid_still_has_its_one_page() {
        assertEquals(1, pageCount(state(count = 0uL, position = null, status = ViewerStatus.Gone, hasNext = false)))
        assertEquals(1, pageCount(state(count = null, position = null, status = ViewerStatus.Gone, hasNext = false)))
    }

    @Test
    fun the_pages_are_the_count_else_as_far_as_is_known() {
        assertEquals(1204, pageCount(state()))
        assertEquals(13, pageCount(state(count = null)))
        assertEquals(12, pageCount(state(count = null, hasNext = false)))
    }

    @Test
    fun a_neighbour_is_the_grids_tile_for_its_page() {
        // Three folder tiles before the items: item 11 is tile 14.
        assertEquals(15L, neighbourTile(state(), 12))
        assertEquals(13L, neighbourTile(state(), 10))
        assertNull(neighbourTile(state(tile = null), 12))
    }

    // --- Over the real core ---

    private val http = CannedHttp()
    private val core = HoardCore(http, MemorySecrets(), Files.createTempDirectory("hoard-viewer-test").toString(), null)
    private val grids = mutableListOf<GridLogic>()
    private val viewers = mutableListOf<ViewerLogic>()

    @After
    fun stop() {
        viewers.forEach { it.close() }
        grids.forEach { it.close() }
    }

    private fun id(n: Int) = "00000000-0000-0000-0000-${n.toString().padStart(12, '0')}"

    private fun items(total: Int) =
        """{"total":$total,"offset":0,"sort":"added:desc","default_sort":"added:desc","until":9,"items":[""" +
            (1..total).joinToString(",") {
                """{"id":"${id(it)}","kind":"image","title":"item $it",""" +
                    """"file_name":null,"duration_ms":null,"file":"b3:${"0".repeat(64)}","page_count":1,"sort_value":null}"""
            } + "]}"

    private fun itemJson(n: Int) =
        """{"id":"${id(n)}","kind":"image","page_count":1,"title":"item $n","description":null,"artist":null,""" +
            """"source":null,"rating":null,"content_at":null,"inbox":false,"sensitive":false,"processing":false,""" +
            """"trashed_at":null,"added_at":1,"added_by":1,"added_by_name":"ann","changed_at":1,"changed_by":null,""" +
            """"changed_by_name":null,"tags":[],"collections":[],"fields":[],"pages":[{"position":0,"versions":[""" +
            """{"id":$n,"blob":"b3:${"0".repeat(64)}","size":10,"is_default":true,"file_name":"$n.png",""" +
            """"media_type":"image/png","kind":"image","width":10,"height":10,"duration_ms":null}]}],"attachments":[]}"""

    private fun itemPath(n: Int) = "/api/items/${id(n)}"

    /** A library of [total] items in All, each readable unless left out. */
    private fun library(total: Int, readable: IntRange = 1..total) {
        http.extra["/api/places/all/items"] = items(total)
        for (n in readable) http.extra[itemPath(n)] = itemJson(n)
        runBlocking { core.pair(dev.beaw.hoard.testing.PAIRING_LINK, "Phone") }
    }

    private fun grid() = GridLogic(core, Place.All, 0) { CompletableDeferred<Unit>().await() }.also { grids.add(it) }

    private fun viewer(grid: GridLogic, position: Long, children: Long? = 0) =
        ViewerLogic.open(grid, position, children)!!.also { viewers.add(it) }

    private fun <T> within(block: suspend () -> T): T = runBlocking { withTimeout(30.seconds) { block() } }

    private fun ViewerLogic.until(what: (ViewerView) -> Boolean): ViewerView = within { views().first(what) }

    @Test
    fun opening_at_a_tile_gives_that_item_and_its_position() {
        library(5)
        val view = viewer(grid(), 2).until { it.state.status == ViewerStatus.Ready }
        assertEquals(2uL, view.state.position)
        assertEquals("item 3", view.title)
        assertEquals(5uL, view.state.count)
        assertTrue(view.page is ViewerPage.Picture)
        assertEquals("3.png", (view.page as ViewerPage.Picture).file.fileName)
    }

    @Test
    fun next_previous_and_go_move_the_viewer_as_the_pager_settles() {
        library(5)
        val viewer = viewer(grid(), 2)
        viewer.until { it.state.status == ViewerStatus.Ready }
        viewer.next()
        assertEquals("item 4", viewer.until { it.state.position == 3uL && it.state.status == ViewerStatus.Ready }.title)
        viewer.previous()
        viewer.until { it.state.position == 2uL && it.state.status == ViewerStatus.Ready }
        // The pager settles on a page: the viewer follows it.
        viewer.go(4)
        assertEquals("item 5", viewer.until { it.state.position == 4uL && it.state.status == ViewerStatus.Ready }.title)
        assertFalse(viewer.state()!!.hasNext)
    }

    @Test
    fun a_read_that_does_not_answer_is_the_failed_page_and_try_again_reads_it_again() {
        library(3)
        http.unreachable.add(itemPath(2))
        val viewer = viewer(grid(), 1)
        val failed = viewer.until { it.state.status is ViewerStatus.Failed }
        assertEquals(ViewerPage.Failed(GridReason.NoAnswer, true), failed.page)
        http.unreachable.clear()
        viewer.retry()
        val again = viewer.until { it.state.status == ViewerStatus.Ready }
        assertTrue(again.page is ViewerPage.Picture)
        assertEquals(1, again.attempt)
    }

    @Test
    fun an_item_the_library_no_longer_has_is_gone_with_whether_another_follows() {
        // Item 2 answers 404, item 3 does not exist past the end.
        library(3, readable = 1..1)
        val middle = viewer(grid(), 1).until { it.state.status == ViewerStatus.Gone }
        assertEquals(ViewerPage.Gone(true), middle.page)
        val last = viewer(grid(), 2).until { it.state.status == ViewerStatus.Gone }
        assertEquals(ViewerPage.Gone(false), last.page)
    }

    @Test
    fun a_picture_coil_could_not_show_is_its_page_until_try_again() {
        // With the stream open the address is chosen again only when the network changes.
        http.streamUp = true
        library(2)
        val viewer = viewer(grid(), 0)
        // A failure counts once the request carries the token.
        fun ViewerView.withToken() = state.status == ViewerStatus.Ready && state.item?.file?.request?.asked()?.authorized == true
        val ready = viewer.until { it.withToken() }
        viewer.imageFailed(ready.state.item!!.id, ready.state.item!!.file!!.request.ask(), ImageFailure.Decode)
        assertEquals(ViewerPage.CannotDecode("PNG"), viewer.until { it.page is ViewerPage.CannotDecode }.page)
        // Another item's failure is not this one's.
        viewer.next()
        val second = viewer.until { it.state.position == 1uL && it.withToken() }
        assertTrue(second.page is ViewerPage.Picture)
        viewer.imageFailed(id(2), Ask(second.state.item!!.file!!.request.asked(), second.tokenless), ImageFailure.Fetch)
        assertEquals(ViewerPage.Failed(GridReason.NoAnswer, true), viewer.until { it.page is ViewerPage.Failed }.page)
        viewer.retry()
        assertTrue(viewer.until { it.attempt == 1 }.page is ViewerPage.Picture)
    }

    @Test
    fun a_picture_that_did_not_come_is_asked_for_again_when_the_core_gives_another_request() {
        http.streamUp = true
        library(2)
        val viewer = viewer(grid(), 0)
        val ready = viewer.until { it.state.status == ViewerStatus.Ready && it.state.item?.file?.request?.asked()?.authorized == true }
        val item = ready.state.item!!
        viewer.imageFailed(item.id, Ask(item.file!!.request.asked(), ready.tokenless), ImageFailure.Fetch)
        viewer.until { it.page is ViewerPage.Failed }
        // The network changed: while an address is chosen the core gives the request without the token.
        http.holdPath = "/api/prove"
        core.networkChanged()
        val again = viewer.until { it.page is ViewerPage.Picture }
        assertFalse((again.page as ViewerPage.Picture).file.request.asked().authorized)
        http.release.complete(Unit)
    }

    @Test
    fun a_failure_is_forgotten_though_the_same_request_is_given_again_after_one_without_the_token() {
        for (failed in ImageFailure.entries) assertForgotten(failed)
    }

    private fun assertForgotten(failed: ImageFailure) {
        val http = CannedHttp()
        val core = HoardCore(http, MemorySecrets(), Files.createTempDirectory("hoard-viewer-test").toString(), null)
        http.extra["/api/places/all/items"] = items(1)
        http.extra[itemPath(1)] = itemJson(1)
        // With the stream open the address is chosen again only when the network changes.
        http.streamUp = true
        runBlocking { core.pair(dev.beaw.hoard.testing.PAIRING_LINK, "Phone") }
        val grid = GridLogic(core, Place.All, 0) { CompletableDeferred<Unit>().await() }.also { grids.add(it) }
        val viewer = viewer(grid, 0)
        val ready = viewer.until { it.state.status == ViewerStatus.Ready && it.state.item?.file?.request?.asked()?.authorized == true }
        val item = ready.state.item!!
        val request = item.file!!.request
        viewer.imageFailed(item.id, Ask(request.asked(), ready.tokenless), failed)
        viewer.until { it.page !is ViewerPage.Picture }
        http.holdPath = "/api/prove"
        core.networkChanged()
        viewer.until { it.state.item?.file?.request?.asked()?.authorized == false }
        http.release.complete(Unit)
        val again = viewer.until { it.state.item?.file?.request?.asked()?.authorized == true }
        assertEquals(request.asked(), again.state.item!!.file!!.request.asked())
        assertTrue("$failed", again.page is ViewerPage.Picture)
        // The one made before is reported late: it is dropped.
        viewer.imageFailed(item.id, Ask(request.asked(), ready.tokenless), failed)
        assertTrue("$failed", viewer.until { true }.page is ViewerPage.Picture)
        // One of the picture made now stands.
        viewer.imageFailed(item.id, Ask(request.asked(), again.tokenless), failed)
        viewer.until { it.page !is ViewerPage.Picture }
    }

    @Test
    fun no_failure_of_a_request_without_the_token_counts() {
        http.streamUp = true
        library(1)
        val viewer = viewer(grid(), 0)
        val ready = viewer.until { it.state.status == ViewerStatus.Ready }
        val item = ready.state.item!!
        val bare = item.file!!.request.asked().copy(headers = emptyList())
        for (failed in ImageFailure.entries) {
            viewer.imageFailed(item.id, Ask(bare, ready.tokenless), failed)
            assertTrue("$failed", viewer.until { true }.page is ViewerPage.Picture)
        }
    }

    private fun HttpRequest.ask() = Ask(asked())

    @Test
    fun a_viewer_restored_before_its_grid_is_read_opens_at_its_position() {
        library(5)
        val view = viewer(grid(), 3, children = null).until { it.state.position == 3uL && it.state.status == ViewerStatus.Ready }
        assertEquals("item 4", view.title)
    }

    @Test
    fun after_close_nothing_the_viewer_started_reaches_the_library() {
        library(3)
        // The item's read is held from the start, so it cannot answer after the test has moved on.
        http.holdPath = itemPath(1)
        val grid = grid()
        val viewer = viewer(grid, 0)
        within { http.reached.await() }
        viewer.close()
        val closedAt = http.paths.size
        http.release.complete(Unit)
        // A sentinel: the grid's own read, asked for after the close, arrives; no item read came before it.
        grid.reload()
        within { grid.states().first { !it.refreshing && it.status != dev.beaw.hoard.core.GridStatus.Loading } }
        val after = http.paths.drop(closedAt)
        assertTrue(after.any { it.startsWith("/api/places/all/items") })
        assertFalse(after.any { it.startsWith("/api/items/") })
        // The views end once closed.
        assertEquals(emptyList<ViewerView>(), within { viewer.views().toList() })
    }

    @Test
    fun a_frame_has_its_shape_give_or_take_a_rounded_pixel() {
        // A 16:9 box across a 1080-pixel page, its height rounded.
        assertTrue(hasShape(1080, 608, 16f / 9f))
        // A very wide film in a narrow page: 40 pixels high, where a pixel is 2.5 %.
        assertTrue(hasShape(400, 41, 10f))
        assertTrue(hasShape(41, 400, 0.1f))
        // The whole page, before the frame takes the shape.
        assertFalse(hasShape(1080, 2200, 16f / 9f))
        assertFalse(hasShape(0, 0, 16f / 9f))
    }
}
