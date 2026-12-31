package dev.beaw.hoard.ui.search

import dev.beaw.hoard.core.EmptyKind
import dev.beaw.hoard.core.GridFailure
import dev.beaw.hoard.core.GridState
import dev.beaw.hoard.core.GridStatus
import dev.beaw.hoard.core.Mistake
import dev.beaw.hoard.core.MistakeKind
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.core.QueryCheck
import dev.beaw.hoard.core.QueryState
import dev.beaw.hoard.core.RecentSearch
import dev.beaw.hoard.core.SearchAnswer
import dev.beaw.hoard.core.SearchView
import dev.beaw.hoard.core.Suggestion
import dev.beaw.hoard.core.SuggestionKind
import dev.beaw.hoard.core.TextSpan
import kotlin.coroutines.coroutineContext
import kotlin.time.Duration.Companion.seconds
import kotlinx.coroutines.CompletableDeferred
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.receiveAsFlow
import kotlinx.coroutines.runBlocking
import kotlinx.coroutines.withTimeout
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The typing logic (docs/design/android-screens.md, "Search"), over doubles for the editor
 * and the grids. It runs on the test's own event loop, which moves only when the test
 * waits for a state or an event; no test sleeps, and none polls a fixed time.
 */
class SearchLogicTest {
    private val good = QueryCheck(QueryState.GOOD, emptyList())

    private fun wrong(start: Int, end: Int, kind: MistakeKind = MistakeKind.MISSING_KEY) =
        QueryCheck(QueryState.WRONG, listOf(Mistake(TextSpan(start.toUInt(), end.toUInt()), kind, false)))

    private fun tag(name: String, at: Int) = Suggestion(
        name, TextSpan(0u, 0u), name, TextSpan(at.toUInt(), at.toUInt()), SuggestionKind.Tag(1L, name, null, 1uL, false),
    )

    /** The editor: checks from [checks] (good for any other text) and suggests as each call is let answer. */
    private class Editor : QueryText {
        val checks = HashMap<String, QueryCheck>()
        val calls = Channel<Call>(Channel.UNLIMITED)

        class Call(val text: String, val cursor: Int, val answer: CompletableDeferred<List<Suggestion>>) {
            /** Completed when the read this call is was cancelled: a newer one took its place. */
            val cancelled = CompletableDeferred<Unit>()
        }

        override fun check(text: String): QueryCheck = checks[text] ?: QueryCheck(QueryState.GOOD, emptyList())

        override suspend fun suggest(text: String, cursor: Int, limit: Int): List<Suggestion> {
            val call = Call(text, cursor, CompletableDeferred())
            calls.send(call)
            check(limit == 8)
            try {
                return call.answer.await()
            } catch (e: kotlinx.coroutines.CancellationException) {
                call.cancelled.complete(Unit)
                throw e
            }
        }
    }

    private class Pending(override val id: Long) : PendingSearch {
        var kept = 0
        var discarded = 0
        private val sent = Channel<GridState>(Channel.UNLIMITED)
        private val consumed = Channel<Unit>(Channel.UNLIMITED)

        override fun states(): Flow<GridState> {
            return sent.receiveAsFlow().onEach { consumed.send(Unit) }
        }

        /** The grid is closed under the search: its states end, as the real grid's do. */
        fun end() {
            sent.close()
        }

        /** Gives the logic [state] and returns once it has taken it up: what it decided is then done. */
        suspend fun push(state: GridState) {
            sent.send(state)
            consumed.receive()
        }

        override fun keep() {
            kept++
        }

        override fun discard() {
            discarded++
        }
    }

    private class Source : SearchSource {
        val begun = mutableListOf<Triple<Place, String, Boolean>>()

        val pendings = mutableListOf<Pending>()
        var recents = emptyList<RecentSearch>()
        var forgotten = 0

        override fun begin(place: Place, text: String, everywhere: Boolean): PendingSearch {
            begun.add(Triple(place, text, everywhere))
            return Pending(pendings.size + 1L).also { pendings.add(it) }
        }

        override fun recent() = recents

        override fun forget() {
            forgotten++
            recents = emptyList()
        }
    }

    private fun gridState(
        status: GridStatus,
        check: QueryCheck = good,
        refreshing: Boolean = false,
        everywhere: Boolean = false,
        searching: Boolean = true,
        answer: SearchAnswer = SearchAnswer.RESULTS,
        place: Place = Place.All,
        name: String? = null,
        scoped: Boolean = true,
    ) = GridState(
        place, name, emptyList(), null, 0uL, 3uL, status, null, null, emptyList(),
        false, false, false, refreshing, 0uL, true, scoped,
        if (searching) SearchView("x", everywhere, check, answer, answer == SearchAnswer.RESULTS) else null,
        null, false,
    )

    private val ready = GridStatus.Ready

    private fun <T> within(block: suspend () -> T): T = runBlocking { withTimeout(30.seconds) { block() } }

    /** Runs [body] with the logic over [editor] and [source], on the test's own event loop. */
    private fun run(editor: Editor = Editor(), source: Source = Source(), body: suspend CoroutineScope.(SearchLogic, Editor, Source) -> Unit) =
        within {
            val job = Job()
            val logic = SearchLogic(editor, source, CoroutineScope(coroutineContext + job))
            try {
                kotlinx.coroutines.coroutineScope { body(logic, editor, source) }
            } finally {
                job.cancel()
            }
        }

    private suspend fun SearchLogic.until(test: (Typing) -> Boolean): Typing = typing.first(test)

    @Test
    fun the_syntax_check_follows_each_change_of_the_text_at_once() = run { logic, editor, _ ->
        editor.checks["a:"] = wrong(0, 2)
        logic.edit("a:", 2)
        assertEquals(QueryState.WRONG, logic.typing.value.check.state)
        assertEquals("a:", logic.typing.value.text)
        logic.edit("a", 1)
        assertEquals(QueryState.GOOD, logic.typing.value.check.state)
    }

    @Test
    fun suggestions_follow_the_cursor_and_an_older_answer_never_replaces_a_newer() = run { logic, editor, _ ->
        logic.open(Place.All, scoped = false, everywhere = false, text = "")
        logic.edit("sk", 2)
        val first = editor.calls.receive()
        assertEquals("sk" to 2, first.text to first.cursor)
        // The cursor moves in the same text: the newer read cancels the older.
        logic.edit("sk", 0)
        val second = editor.calls.receive()
        assertEquals(0, second.cursor)
        second.answer.complete(listOf(tag("sketch", 0)))
        val shown = logic.until { it.suggestions.isNotEmpty() }
        assertEquals("sketch", shown.suggestions.single().shown)
        // The older read was cancelled when the newer began; its answer comes to nothing.
        first.cancelled.await()
        first.answer.complete(listOf(tag("skull", 2)))
        assertEquals("sketch", logic.typing.value.suggestions.single().shown)
    }

    @Test
    fun suggestions_for_older_text_are_not_kept_when_the_text_changes() = run { logic, editor, _ ->
        logic.open(Place.All, scoped = false, everywhere = false, text = "")
        logic.edit("sk", 2)
        editor.calls.receive().answer.complete(listOf(tag("sketch", 0)))
        logic.until { it.suggestions.isNotEmpty() }
        logic.edit("ske", 3)
        assertTrue(logic.typing.value.suggestions.isEmpty())
        logic.edit("", 0)
        assertTrue(logic.typing.value.suggestions.isEmpty())
    }

    @Test
    fun nothing_is_suggested_while_typing_is_closed_and_the_open_text_is_read_at_its_cursor() = run { logic, editor, _ ->
        logic.edit("sk", 2)
        logic.open(Place.All, scoped = false, everywhere = false, text = "sk", cursor = 1)
        val call = editor.calls.receive()
        assertEquals("sk" to 1, call.text to call.cursor)
        logic.close()
        logic.edit("ske", 3)
        // A sentinel: an open text is read, and no read came before it.
        logic.open(Place.All, scoped = false, everywhere = false, text = "zz")
        assertEquals("zz", editor.calls.receive().text)
    }

    @Test
    fun opening_lists_the_recent_searches_and_forgetting_empties_them() = run { logic, _, source ->
        source.recents = listOf(RecentSearch("a", Place.Inbox, false), RecentSearch("b", Place.All, true))
        logic.open(Place.Inbox, scoped = true, everywhere = false, text = "")
        assertEquals(source.recents, logic.typing.value.recent)
        assertTrue(logic.typing.value.scoped)
        logic.forgetRecent()
        assertEquals(1, source.forgotten)
        assertTrue(logic.typing.value.recent.isEmpty())
    }

    @Test
    fun a_wrong_syntax_check_blocks_submit_and_an_incomplete_one_too() = run { logic, editor, source ->
        editor.checks["x:"] = wrong(0, 2)
        editor.checks["\"x"] = QueryCheck(QueryState.INCOMPLETE, listOf(Mistake(TextSpan(0u, 2u), MistakeKind.UNTERMINATED_STRING, true)))
        logic.edit("x:", 2)
        logic.submit()
        logic.edit("\"x", 2)
        logic.submit()
        logic.edit("   ", 3)
        logic.submit()
        assertTrue(source.begun.isEmpty())
        assertFalse(logic.typing.value.submitting)
    }

    @Test
    fun a_mistake_only_the_library_finds_keeps_typing_open_and_clears_on_the_next_edit() = run { logic, _, source ->
        logic.open(Place.All, scoped = false, everywhere = false, text = "")
        logic.edit("nosuch", 6)
        logic.submit()
        assertTrue(logic.typing.value.submitting)
        assertEquals(Triple(Place.All, "nosuch", false), source.begun.single())
        val mistake = Mistake(TextSpan(0u, 6u), MistakeKind.NO_SUCH_TAG, false)
        source.pendings[0].push(gridState(GridStatus.Loading, QueryCheck(QueryState.WRONG, listOf(mistake)), answer = SearchAnswer.REFUSED))
        val typing = logic.until { !it.submitting }
        assertEquals(listOf(mistake), typing.libraryMistakes)
        assertEquals(mistake, typing.shownMistake)
        assertEquals(listOf(mistake.span), typing.markedSpans)
        // Nothing was kept, and the grid made for it is dropped.
        assertEquals(0, source.pendings[0].kept)
        assertEquals(1, source.pendings[0].discarded)
        assertTrue(logic.answers.tryReceive().isFailure)
        logic.edit("nosuch ", 7)
        assertTrue(logic.typing.value.libraryMistakes.isEmpty())
    }

    @Test
    fun a_good_answer_keeps_the_search_and_hands_the_grid_over() = run { logic, _, source ->
        logic.open(Place.Collection(4), scoped = true, everywhere = false, text = "")
        logic.edit("sketch", 6)
        logic.setEverywhere(true)
        logic.submit()
        val pending = source.pendings[0]
        // The place answers first: the search has not (the core says it is being read).
        pending.push(gridState(ready, answer = SearchAnswer.READING))
        assertTrue(logic.answers.tryReceive().isFailure)
        assertTrue(logic.typing.value.submitting)
        pending.push(gridState(ready))
        val answered = logic.answers.receive()
        assertEquals(Triple(Place.Collection(4), "sketch", true), Triple(answered.place, answered.text, answered.everywhere))
        assertEquals(pending.id, answered.pending.id)
        assertEquals(1, pending.kept)
        assertEquals(0, pending.discarded)
        assertFalse(logic.typing.value.submitting)
    }

    @Test
    fun an_empty_result_and_a_failure_both_open_the_results() = run { logic, _, source ->
        logic.edit("a", 1)
        logic.submit()
        source.pendings[0].push(gridState(GridStatus.Empty(EmptyKind.NoMatches(false))))
        assertEquals("a", logic.answers.receive().text)
        logic.edit("b", 1)
        logic.submit()
        source.pendings[1].push(gridState(GridStatus.Failed(GridFailure.NoAnswer, true)))
        assertEquals("b", logic.answers.receive().text)
        assertEquals(1, source.pendings[1].kept)
    }

    @Test
    fun a_new_submit_or_an_edit_drops_the_pending_search_at_once() = run { logic, _, source ->
        logic.edit("a", 1)
        logic.submit()
        logic.submit()
        assertEquals(2, source.begun.size)
        assertEquals(1, source.pendings[0].discarded)
        logic.edit("ab", 2)
        assertEquals(1, source.pendings[1].discarded)
        assertFalse(logic.typing.value.submitting)
        // An answer to the dropped search comes to nothing: the next search's answer is the first there is.
        logic.submit()
        source.pendings[2].push(gridState(ready))
        assertEquals(3L, logic.answers.receive().pending.id)
        assertEquals(0, source.pendings[1].kept)
    }

    @Test
    fun closing_drops_the_pending_search() = run { logic, _, source ->
        logic.edit("a", 1)
        logic.submit()
        logic.close()
        assertEquals(1, source.pendings[0].discarded)
        assertFalse(logic.typing.value.submitting)
    }

    @Test
    fun a_recent_search_runs_in_its_own_place_and_scope() = run { logic, _, source ->
        logic.open(Place.All, scoped = false, everywhere = false, text = "")
        logic.submitRecent(RecentSearch("sketch", Place.Tag(9), false))
        assertEquals(Triple(Place.Tag(9), "sketch", false), source.begun.single())
        assertEquals("sketch", logic.typing.value.text)
        source.pendings[0].push(gridState(ready))
        val answered = logic.answers.receive()
        assertEquals(Place.Tag(9), answered.place)
    }

    @Test
    fun a_grid_that_ends_before_it_answers_leaves_typing_open_and_dropped() = run { logic, _, source ->
        logic.edit("a", 1)
        logic.submit()
        source.pendings[0].push(gridState(ready, answer = SearchAnswer.READING))
        source.pendings[0].end()
        logic.until { !it.submitting }
        assertEquals(1, source.pendings[0].discarded)
        assertEquals(0, source.pendings[0].kept)
        assertTrue(logic.answers.tryReceive().isFailure)
    }

    @Test
    fun the_answer_is_told_from_the_state() {
        assertNull(answerOf(gridState(ready, answer = SearchAnswer.READING)))
        assertNull(answerOf(gridState(GridStatus.Loading, answer = SearchAnswer.READING)))
        assertNull(answerOf(gridState(ready, answer = SearchAnswer.UNREAD)))
        assertEquals(PendingAnswer.Results, answerOf(gridState(ready)))
        assertEquals(PendingAnswer.Results, answerOf(gridState(GridStatus.Empty(EmptyKind.NoMatches(true)))))
        assertEquals(
            PendingAnswer.Results,
            answerOf(gridState(GridStatus.Failed(GridFailure.Gone, false), answer = SearchAnswer.FAILED)),
        )
        assertNull(answerOf(gridState(ready, searching = false)))
        val mistake = Mistake(TextSpan(0u, 1u), MistakeKind.UNKNOWN_KEY, false)
        assertEquals(
            PendingAnswer.Mistakes(listOf(mistake)),
            answerOf(gridState(GridStatus.Loading, QueryCheck(QueryState.WRONG, listOf(mistake)), answer = SearchAnswer.REFUSED)),
        )
    }

    @Test
    fun reopening_for_the_same_place_keeps_the_pending_search_and_what_was_found() = run { logic, editor, source ->
        logic.open(Place.All, scoped = false, everywhere = false, text = "")
        logic.edit("sk", 2)
        editor.calls.receive().answer.complete(listOf(tag("sketch", 0)))
        logic.until { it.suggestions.isNotEmpty() }
        logic.submit()
        // The device turned: the frame opens typing again, with the field's text.
        logic.open(Place.All, scoped = false, everywhere = false, text = "sk", cursor = 2)
        assertTrue(logic.typing.value.submitting)
        assertEquals(0, source.pendings[0].discarded)
        assertEquals(1, source.begun.size)
        assertEquals("sketch", logic.typing.value.suggestions.single().shown)
        // The library's mistakes stay too.
        val mistake = Mistake(TextSpan(0u, 2u), MistakeKind.NO_SUCH_TAG, false)
        source.pendings[0].push(gridState(GridStatus.Loading, QueryCheck(QueryState.WRONG, listOf(mistake)), answer = SearchAnswer.REFUSED))
        logic.until { !it.submitting }
        logic.open(Place.All, scoped = false, everywhere = false, text = "sk", cursor = 2)
        assertEquals(listOf(mistake), logic.typing.value.libraryMistakes)
        // Another place starts typing afresh.
        logic.open(Place.Inbox, scoped = true, everywhere = false, text = "sk", cursor = 2)
        assertTrue(logic.typing.value.libraryMistakes.isEmpty())
    }

    @Test
    fun reopening_reads_the_suggestions_again_when_they_were_dropped() = run { logic, editor, _ ->
        logic.open(Place.All, scoped = false, everywhere = false, text = "")
        logic.edit("sk", 2)
        editor.calls.receive()
        logic.open(Place.All, scoped = false, everywhere = false, text = "sk", cursor = 2)
        val again = editor.calls.receive()
        assertEquals("sk" to 2, again.text to again.cursor)
    }

    @Test
    fun a_recent_search_the_library_refuses_leaves_typing_in_the_place_and_scope_it_was_made_in() = run { logic, _, source ->
        logic.open(Place.All, scoped = false, everywhere = false, text = "")
        logic.submitRecent(RecentSearch("sketch", Place.Collection(4), false))
        val mistake = Mistake(TextSpan(0u, 6u), MistakeKind.NO_SUCH_TAG, false)
        source.pendings[0].push(
            gridState(
                GridStatus.Loading, QueryCheck(QueryState.WRONG, listOf(mistake)),
                answer = SearchAnswer.REFUSED, place = Place.Collection(4), name = "Anatomy",
            ),
        )
        val typing = logic.until { !it.submitting }
        assertEquals(Place.Collection(4), typing.place)
        assertTrue(typing.scoped)
        assertFalse(typing.everywhere)
        assertEquals("Anatomy", typing.placeName)
        // Typed again, it runs where the recent was made.
        logic.edit("sketch ", 7)
        logic.submit()
        assertEquals(Triple(Place.Collection(4), "sketch ", false), source.begun[1])
    }

    @Test
    fun a_scope_chosen_while_a_search_is_pending_runs_it_again_in_that_scope() = run { logic, _, source ->
        logic.open(Place.Collection(4), scoped = true, everywhere = false, text = "")
        logic.edit("a", 1)
        logic.submit()
        logic.setEverywhere(true)
        assertEquals(1, source.pendings[0].discarded)
        assertEquals(Triple(Place.Collection(4), "a", true), source.begun[1])
        assertTrue(logic.typing.value.everywhere)
        assertTrue(logic.typing.value.submitting)
        // Nothing pending: the chip only changes the scope.
        source.pendings[1].push(gridState(ready))
        logic.answers.receive()
        logic.open(Place.Collection(4), scoped = true, everywhere = false, text = "a")
        logic.setEverywhere(false)
        assertEquals(2, source.begun.size)
    }

    @Test
    fun closing_discards_an_answer_nobody_took() = run { logic, _, source ->
        logic.edit("a", 1)
        logic.submit()
        source.pendings[0].push(gridState(ready))
        logic.close()
        assertEquals(1, source.pendings[0].discarded)
        assertTrue(logic.answers.tryReceive().isFailure)
    }
}
