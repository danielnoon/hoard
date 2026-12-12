// The typing view's logic, with no Compose types so host tests run it
// (docs/design/android-screens.md, "Search"; docs/design/interaction.md, "Search").
package dev.beaw.hoard.ui.search

import dev.beaw.hoard.core.GridState
import dev.beaw.hoard.core.GridStatus
import dev.beaw.hoard.core.Mistake
import dev.beaw.hoard.core.Place
import dev.beaw.hoard.core.QueryCheck
import dev.beaw.hoard.core.QueryEditingException
import dev.beaw.hoard.core.QueryEditor
import dev.beaw.hoard.core.QueryState
import dev.beaw.hoard.core.RecentSearch
import dev.beaw.hoard.core.SearchAnswer
import dev.beaw.hoard.core.Suggestion
import dev.beaw.hoard.core.TextSpan
import kotlinx.coroutines.CancellationException
import kotlinx.coroutines.CoroutineScope
import kotlinx.coroutines.ExperimentalCoroutinesApi
import kotlinx.coroutines.Job
import kotlinx.coroutines.channels.Channel
import kotlinx.coroutines.flow.Flow
import kotlinx.coroutines.flow.MutableStateFlow
import kotlinx.coroutines.flow.StateFlow
import kotlinx.coroutines.flow.collectLatest
import kotlinx.coroutines.flow.first
import kotlinx.coroutines.flow.mapNotNull
import kotlinx.coroutines.flow.onEach
import kotlinx.coroutines.flow.update
import kotlinx.coroutines.launch

/** The most suggestions the list holds. */
const val MOST_SUGGESTIONS = 8

/** The query editor, as typing needs it; [CoreQueryText] is the core's. */
interface QueryText {
    /** The syntax mistakes of [text], at once. */
    fun check(text: String): QueryCheck

    /** What completes the word at [cursor] of [text], at most [limit]; nothing when the library does not answer. */
    suspend fun suggest(text: String, cursor: Int, limit: Int): List<Suggestion>
}

/** [QueryText] over the core's editor, in UTF-16 units. */
class CoreQueryText(private val editor: QueryEditor) : QueryText {
    override fun check(text: String): QueryCheck = editor.check(text)

    override suspend fun suggest(text: String, cursor: Int, limit: Int): List<Suggestion> =
        try {
            editor.suggest(text, cursor.toUInt(), limit.toUInt())
        } catch (e: QueryEditingException) {
            emptyList()
        }
}

/** A search whose grid has been made and is awaiting the library's answer, before it is shown. */
interface PendingSearch {
    val id: Long

    /** The grid's states: the current one first. They end if the grid is closed. */
    fun states(): Flow<GridState>

    /** Adds the search to the library's recent searches. */
    fun keep()

    /** Closes the grid at once. */
    fun discard()
}

/** What typing asks of the grids. */
interface SearchSource {
    /** Makes the grid of [text] in [place] and starts the search; null where it cannot be made. */
    fun begin(place: Place, text: String, everywhere: Boolean): PendingSearch?

    /** The library's recent searches, newest first. */
    fun recent(): List<RecentSearch>

    /** Empties the library's recent searches. */
    fun forget()
}

/** What the library's first answer to a search was. */
sealed interface PendingAnswer {
    /** The library found mistakes in the text. */
    data class Mistakes(val mistakes: List<Mistake>) : PendingAnswer

    /** The search was read: its results are shown, or its first read failed. */
    data object Results : PendingAnswer
}

/**
 * The library's first answer to the search a grid was set to, from its [state], or null while
 * it is out: the core says how far the text is answered ([SearchAnswer]).
 */
fun answerOf(state: GridState): PendingAnswer? {
    val view = state.search ?: return null
    return when (view.answer) {
        SearchAnswer.RESULTS, SearchAnswer.FAILED -> PendingAnswer.Results
        SearchAnswer.REFUSED -> PendingAnswer.Mistakes(view.check.mistakes)
        SearchAnswer.READING, SearchAnswer.UNREAD -> null
    }
}

/** What the typing view shows. */
data class Typing(
    val text: String = "",
    /** The cursor's place in [text], in UTF-16 units. */
    val cursor: Int = 0,
    /** The place search was opened in, which a good search runs in. */
    val place: Place = Place.All,
    /** Whether [place] offers the two scopes. */
    val scoped: Boolean = false,
    /** The whole library rather than [place] and everything beneath it. */
    val everywhere: Boolean = false,
    val check: QueryCheck = QueryCheck(QueryState.GOOD, emptyList()),
    /** What completes the word at [cursor] of [text]; none for older text or an older cursor. */
    val suggestions: List<Suggestion> = emptyList(),
    val recent: List<RecentSearch> = emptyList(),
    /** The name of [place] when typing is for one that is not the frame's (a recent search's); null for the Inbox too. */
    val placeName: String? = null,
    /** The mistakes the library found in [text] when it was submitted; gone when the text changes. */
    val libraryMistakes: List<Mistake> = emptyList(),
    /** A search is out and the library has not answered. */
    val submitting: Boolean = false,
) {
    /** The mistake whose reason takes the suggestions' place: the first that is wrong. */
    val shownMistake: Mistake? get() = firstWrong(check) ?: libraryMistakes.firstOrNull { !it.unfinished }

    /** What the field underlines. */
    val markedSpans: List<TextSpan> get() = (check.mistakes + libraryMistakes).filter { !it.unfinished }.map { it.span }
}

/** A search the library answered: its grid, handed over to the results, and what it was made of. */
class Answered(val pending: PendingSearch, val place: Place, val text: String, val everywhere: Boolean)

/**
 * The text being typed, its syntax check, suggestions, recent searches and the submit that
 * waits for the library. Calls come from one thread (the main one); [scope] runs what waits.
 */
class SearchLogic(
    private val editor: QueryText,
    private val source: SearchSource,
    private val scope: CoroutineScope,
) {
    private val state = MutableStateFlow(Typing())
    val typing: StateFlow<Typing> = state

    /** The searches the library answered, each once, for the frame to show. */
    val answers = Channel<Answered>(Channel.UNLIMITED)

    /** What the suggestions are read for; nothing is read while typing is closed. */
    private data class Reading(val text: String, val cursor: Int, val open: Boolean, val again: Int = 0)

    private val reading = MutableStateFlow(Reading("", 0, false))
    private var submitting: Job? = null
    private var pending: PendingSearch? = null

    /** What the search out was made of. */
    private class Submitted(val place: Place, val text: String, val everywhere: Boolean)

    private var submittedAs: Submitted? = null

    init {
        scope.launch { suggest() }
    }

    /** Reads the suggestions for each text and cursor, a newer one cancelling the older. */
    @OptIn(ExperimentalCoroutinesApi::class)
    private suspend fun suggest() {
        reading.collectLatest { now ->
            if (!now.open || now.text.isBlank()) return@collectLatest
            val found = editor.suggest(now.text, now.cursor, MOST_SUGGESTIONS)
            state.update { if (it.text == now.text && it.cursor == now.cursor) it.copy(suggestions = found) else it }
        }
    }

    /** Whether typing is open. */
    val isOpen: Boolean get() = reading.value.open

    /** Typing starts in [place] with [text] in the field: the recent searches are read again, a search out is dropped. */
    fun open(place: Place, scoped: Boolean, everywhere: Boolean, text: String, cursor: Int = text.length) {
        val held = state.value
        if (reading.value.open && held.place == place) {
            // Opened again for the same place (the device turned): what is held stays.
            if (text != held.text) {
                edit(text, cursor)
            } else if (cursor != held.cursor) {
                state.update { it.copy(cursor = cursor, suggestions = emptyList()) }
            }
            state.update { it.copy(scoped = scoped, everywhere = it.everywhere && scoped) }
            val now = state.value
            reading.update { Reading(now.text, now.cursor, true, if (now.suggestions.isEmpty()) it.again + 1 else it.again) }
            return
        }
        drop()
        state.value = Typing(
            text = text,
            cursor = cursor.coerceIn(0, text.length),
            place = place,
            scoped = scoped,
            everywhere = everywhere && scoped,
            check = editor.check(text),
            recent = source.recent(),
        )
        reading.value = Reading(text, state.value.cursor, true)
    }

    /** Typing ends: a search still out is dropped, and so is an answer nobody took. */
    fun close() {
        drop()
        while (true) {
            val untaken = answers.tryReceive().getOrNull() ?: break
            untaken.pending.discard()
        }
        reading.update { it.copy(open = false) }
    }

    /** The field now holds [text] with the cursor at [cursor]. */
    fun edit(text: String, cursor: Int) {
        val before = state.value
        if (text == before.text && cursor == before.cursor) return
        if (text != before.text) {
            drop()
            state.update {
                it.copy(
                    text = text,
                    cursor = cursor,
                    check = editor.check(text),
                    suggestions = emptyList(),
                    libraryMistakes = emptyList(),
                )
            }
        } else {
            state.update { it.copy(cursor = cursor, suggestions = emptyList()) }
        }
        reading.update { it.copy(text = text, cursor = cursor) }
    }

    fun setEverywhere(everywhere: Boolean) {
        state.update { it.copy(everywhere = everywhere) }
        // A search out was made in the other scope: it is dropped and made again in this one.
        val out = submittedAs ?: return
        if (pending != null && out.everywhere != everywhere) start(out.place, out.text, everywhere)
    }

    /** Empties the library's recent searches. */
    fun forgetRecent() {
        source.forget()
        state.update { it.copy(recent = emptyList()) }
    }

    /** Runs the text typed, if it can be run, in the place and scope it is typed for. */
    fun submit() {
        val now = state.value
        if (!canSubmit(now.check, now.text)) return
        start(now.place, now.text, now.everywhere && now.scoped)
    }

    /** Runs [recent] in the place and scope it was made in, whatever place typing was opened in. */
    fun submitRecent(recent: RecentSearch) {
        drop()
        state.update {
            it.copy(
                text = recent.text,
                cursor = recent.text.length,
                everywhere = recent.everywhere,
                check = editor.check(recent.text),
                suggestions = emptyList(),
                libraryMistakes = emptyList(),
            )
        }
        reading.update { it.copy(text = recent.text, cursor = recent.text.length) }
        start(recent.place, recent.text, recent.everywhere)
    }

    private fun start(place: Place, text: String, everywhere: Boolean) {
        drop()
        val search = source.begin(place, text, everywhere) ?: return
        pending = search
        submittedAs = Submitted(place, text, everywhere)
        state.update { it.copy(submitting = true) }
        submitting = scope.launch {
            var seen: GridState? = null
            val answer = try {
                search.states().onEach { seen = it }.mapNotNull(::answerOf).first()
            } catch (e: NoSuchElementException) {
                // The grid was closed under the search: typing stays as it is.
                null
            }
            if (pending !== search) return@launch
            pending = null
            when (answer) {
                null -> {
                    search.discard()
                    state.update { it.copy(submitting = false) }
                }
                is PendingAnswer.Mistakes -> {
                    search.discard()
                    // Typing is now for the place and scope the search was made in.
                    val of = seen
                    state.update {
                        val scoped = of?.scopedSearch ?: it.scoped
                        it.copy(
                            submitting = false,
                            libraryMistakes = answer.mistakes,
                            place = place,
                            scoped = scoped,
                            everywhere = everywhere && scoped,
                            placeName = of?.name,
                        )
                    }
                }
                PendingAnswer.Results -> {
                    search.keep()
                    state.update { it.copy(submitting = false) }
                    answers.send(Answered(search, place, text, everywhere))
                }
            }
        }
    }

    /** Ends the search that is out, if one is, closing its grid. */
    private fun drop() {
        submitting?.cancel(CancellationException("dropped"))
        submitting = null
        pending?.discard()
        pending = null
        if (state.value.submitting) state.update { it.copy(submitting = false) }
    }
}
