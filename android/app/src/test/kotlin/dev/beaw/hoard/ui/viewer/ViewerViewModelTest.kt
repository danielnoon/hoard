package dev.beaw.hoard.ui.viewer

import androidx.lifecycle.SavedStateHandle
import androidx.lifecycle.ViewModelProvider
import androidx.lifecycle.ViewModelStore
import androidx.lifecycle.viewmodel.initializer
import androidx.lifecycle.viewmodel.viewModelFactory
import dev.beaw.hoard.core.HoardCore
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.core.ViewerStatus
import dev.beaw.hoard.testing.CannedHttp
import dev.beaw.hoard.testing.DEVICE_TOKEN
import dev.beaw.hoard.testing.MemorySecrets
import dev.beaw.hoard.testing.PAIRING_LINK
import dev.beaw.hoard.ui.GridRef
import dev.beaw.hoard.ui.Viewer
import dev.beaw.hoard.ui.grid.GridHolder
import dev.beaw.hoard.ui.grid.GridsViewModel
import dev.beaw.hoard.ui.library.token
import java.nio.file.Files
import java.util.concurrent.Executor
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.SupervisorJob
import kotlinx.coroutines.asCoroutineDispatcher
import kotlinx.coroutines.cancel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.emptyFlow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import kotlinx.coroutines.yield
import org.junit.After
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotSame
import org.junit.Assert.assertTrue
import org.junit.Test

/** The viewer's entry over the grids' registry and the real core with canned HTTP. */
class ViewerViewModelTest {
    private val http = CannedHttp()
    private val core = HoardCore(http, MemorySecrets(), Files.createTempDirectory("hoard-viewer-vm-test").toString(), null)
    private val scope = CoroutineScope(SupervisorJob() + Dispatchers.Default)
    private val real = GridsViewModel(core, scope)
    private val store = ViewModelStore()
    private val others = mutableListOf<ViewModelStore>()

    /** A store of its own, for a second viewer: cleared with the first. */
    private fun another() = ViewModelStore().also { others.add(it) }
    private val opener = OpenElsewhere(http, Files.createTempDirectory("hoard-viewer-vm-cache").toFile())

    /** The registry, noting at each release whether the viewer's logic was closed by then. */
    private class Recording(private val real: GridsViewModel) : ViewerGrids by real {
        var logic: ViewerLogic? = null
        val closedAtRelease = mutableListOf<Boolean>()

        override fun release(holder: GridHolder) {
            closedAtRelease.add(logic?.isClosed == true)
            real.release(holder)
        }
    }

    private val grids = Recording(real)

    @After
    fun stop() {
        store.clear()
        others.forEach { it.clear() }
        real.closeAll()
        scope.cancel()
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

    private fun library(total: Int) {
        http.extra["/api/places/all/items"] = items(total)
        for (n in 1..total) http.extra["/api/items/${id(n)}"] = itemJson(n)
        runBlocking { core.pair(PAIRING_LINK, "Phone") }
    }

    private fun model(
        position: Long,
        saved: SavedStateHandle = SavedStateHandle(),
        details: DetailsOpenStore = MemoryDetailsOpenStore(),
        into: ViewModelStore = store,
        players: PlayerUsers = PlayerUsers.None,
        libraryNames: Flow<String> = emptyFlow(),
        work: CoroutineScope = scope,
        files: PlaybackFiles = PlaybackFiles(),
    ): ViewerViewModel {
        val key = Viewer("lib", GridRef.OfPlace(token(Place.All)), position)
        val factory = viewModelFactory { initializer { ViewerViewModel(grids, key, saved, opener, details, work, players, libraryNames, files) } }
        return ViewModelProvider.create(into, factory)[ViewerViewModel::class]
    }

    /** The viewer's logic reaching the item at [position], read; the bound only stops a hang. */
    private fun ViewerViewModel.ready(position: Int): ViewerView = runBlocking {
        withTimeout(30.seconds) {
            logic!!.views().first { it.state.position == position.toULong() && it.state.status == ViewerStatus.Ready }
        }
    }

    @Test
    fun leaving_closes_the_viewer_before_it_lets_its_grid_go() {
        library(4)
        val model = model(2)
        model.ready(2)
        val holder = model.holder!!
        grids.logic = model.logic
        assertEquals(1, holder.attached)
        assertEquals(1, holder.viewers)
        store.clear()
        assertEquals(listOf(true), grids.closedAtRelease)
        assertEquals(0, holder.attached)
        assertEquals(0, holder.viewers)
    }

    @Test
    fun when_the_grids_are_made_anew_the_viewer_moves_to_the_new_grid_at_its_item() {
        library(4)
        val model = model(1)
        model.ready(1)
        model.go(2)
        model.ready(2)
        val old = model.holder!!
        val oldLogic = model.logic!!
        grids.logic = oldLogic
        real.startOver()
        model.followGrids()
        val new = model.holder!!
        assertNotSame(old, new)
        assertTrue(oldLogic.isClosed)
        assertEquals(listOf(true), grids.closedAtRelease)
        assertEquals(1, new.attached)
        assertEquals(1, new.viewers)
        assertEquals(id(3), model.ready(2).state.item?.id)
        // Following again with nothing new does nothing.
        model.followGrids()
        assertEquals(new, model.holder)
    }

    @Test
    fun the_details_open_as_the_store_says_and_the_choice_is_kept_in_the_store_and_across_a_restore() {
        library(4)
        val details = MemoryDetailsOpenStore(initial = true)
        val saved = SavedStateHandle()
        val first = model(1, saved, details)
        assertTrue(first.detailsOpen)
        first.openDetails(false)
        assertFalse(first.detailsOpen)
        assertFalse(details.open.value)
        // The next visit starts as the store says.
        details.set(true)
        first.openDetails(true)
        first.openDetails(false)
        // A restore (a turn or process death) has the state the viewer was left in, whatever the store has since.
        store.clear()
        details.set(true)
        val restored = model(1, saved, details, into = another())
        assertFalse(restored.detailsOpen)
        // A new viewer, with nothing saved, takes the store's.
        assertTrue(model(2, SavedStateHandle(), details, into = another()).detailsOpen)
    }

    @Test
    fun a_viewer_under_another_follows_what_the_one_on_top_sets() {
        library(4)
        val details = MemoryDetailsOpenStore()
        val under = model(1, SavedStateHandle(), details)
        val top = model(2, SavedStateHandle(), details, into = another())
        assertFalse(under.detailsOpen)
        top.openDetails(true)
        waitFor { under.detailsOpen }
        top.openDetails(false)
        waitFor { !under.detailsOpen }
    }

    /** Runs what is dispatched to it only when [drain] is called, on the caller's thread. */
    private class HeldExecutor : Executor {
        private val queue = ArrayDeque<Runnable>()

        override fun execute(command: Runnable) {
            synchronized(queue) { queue.addLast(command) }
        }

        fun drain() {
            while (true) (synchronized(queue) { queue.removeFirstOrNull() } ?: return).run()
        }
    }

    @Test
    fun a_viewer_under_another_follows_a_change_made_before_its_own_work_has_run() {
        library(4)
        val details = MemoryDetailsOpenStore()
        val held = HeldExecutor()
        val heldScope = CoroutineScope(SupervisorJob() + held.asCoroutineDispatcher())
        try {
            val under = model(1, SavedStateHandle(), details, work = heldScope)
            val top = model(2, SavedStateHandle(), details, into = another())
            // The one on top changes the store before anything the one under launched has run.
            top.openDetails(true)
            held.drain()
            assertTrue(under.detailsOpen)
        } finally {
            heldScope.cancel()
        }
    }

    /** Counts what viewers ask of the player's connection. */
    private class CountingUsers : PlayerUsers {
        var acquired = 0
        val released = mutableListOf<Any>()

        override fun acquire() {
            acquired++
        }

        override fun release(by: Any) {
            released.add(by)
        }
    }

    @Test
    fun a_viewer_keeps_the_players_connection_open_from_its_making_until_it_is_cleared() {
        library(4)
        val users = CountingUsers()
        val model = model(1, players = users)
        model.ready(1)
        model.go(2)
        model.ready(2)
        assertEquals(1, users.acquired)
        assertEquals(emptyList<Any>(), users.released)
        store.clear()
        assertEquals(1, users.acquired)
        // Released as the viewer it is, so what it held stops.
        assertEquals(listOf<Any>(model), users.released)
    }

    @Test
    fun the_viewer_follows_its_librarys_name_for_the_media_controls() {
        library(4)
        val names = MutableStateFlow("")
        val model = model(1, libraryNames = names)
        assertEquals("", model.library.value)
        names.value = "Home"
        waitFor { model.library.value == "Home" }
    }

    /** Waits for [condition], which another thread brings about; the bound only stops a hang. */
    @Test
    fun the_players_files_follow_the_address_the_core_chooses_with_the_item_left_as_set() {
        val addresses = listOf("http://10.0.0.5:4673", "http://10.0.0.6:4673")
        http.oneLibrary = "10.0.0.5"
        http.extra["/api/places/all/items"] = items(1).replace("\"kind\":\"image\"", "\"kind\":\"video\"")
        http.extra["/api/items/${id(1)}"] = itemJson(1)
            .replace("\"kind\":\"image\"", "\"kind\":\"video\"")
            .replace("image/png", "video/mp4")
        runBlocking { core.pair(PAIRING_LINK.replace("&code=", "&to=http%3A%2F%2F10.0.0.6%3A4673&code="), "Phone") }
        val files = PlaybackFiles()
        val model = model(0, files = files)
        val request = playRequest(model.ready(0))!!
        assertTrue(request.url.startsWith(addresses[0]))
        // As the screen does when it sets the item.
        files.set(request)
        http.downHosts.add("10.0.0.5")
        core.networkChanged()
        waitFor { files.fileFor(request.url)?.url?.startsWith(addresses[1]) == true }
        val played = files.fileFor(request.url)!!
        assertEquals(request.url.removePrefix(addresses[0]), played.url.removePrefix(addresses[1]))
        assertEquals("Bearer $DEVICE_TOKEN", played.headers["authorization"])
    }

    /** The request the model's own view has for the item at [position], once it carries the token. */
    private fun ViewerViewModel.playable(position: Int): PlayRequest {
        fun now() = view?.takeIf { it.state.position == position.toULong() }?.let(::playRequest)
            ?.takeIf { request -> request.headers.any { it.first == "authorization" } }
        var request: PlayRequest? = null
        waitFor { now()?.also { request = it } != null }
        return request!!
    }

    /** A library of two videos and a picture, in that order. */
    private fun videos() {
        http.extra["/api/places/all/items"] = items(3)
        for (n in 1..3) {
            http.extra["/api/items/${id(n)}"] =
                if (n == 3) itemJson(n)
                else itemJson(n).replace("\"kind\":\"image\"", "\"kind\":\"video\"").replace("image/png", "video/mp4")
        }
        http.streamUp = true
        runBlocking { core.pair(PAIRING_LINK, "Phone") }
    }

    @Test
    fun the_players_files_are_emptied_when_the_viewer_that_set_them_no_longer_has_the_item() {
        videos()
        val files = PlaybackFiles()
        val model = model(0, files = files)
        val first = model.playable(0)
        files.set(first, by = model)
        // Another item with a file, and then one with nothing to play, with nothing composed.
        model.logic!!.next()
        waitFor { !files.holds(first.url) }
        model.logic!!.previous()
        waitFor { files.holds(first.url) }
        model.logic!!.go(2)
        waitFor { !files.holds(first.url) }
    }

    @Test
    fun a_covered_viewer_never_empties_what_the_one_on_top_set() {
        videos()
        val files = PlaybackFiles()
        val covered = model(0, into = ViewModelStore(), files = files)
        val top = model(1, files = files)
        val second = top.playable(1)
        files.set(second, by = top)
        covered.ready(0)
        covered.logic!!.next()
        covered.ready(1)
        covered.logic!!.next()
        covered.ready(2)
        assertTrue(files.holds(second.url))
    }

    private fun waitFor(condition: () -> Boolean) = runBlocking {
        withTimeout(30.seconds) { while (!condition()) yield() }
    }
}
