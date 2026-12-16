package dev.beaw.hoard.ui.viewer

import kotlinx.coroutines.runBlocking
import org.junit.Assert.assertEquals
import org.junit.Test

/** The exit a popped viewer runs, and the one a viewer covered by a page does not. */
class ViewerExitsTest {
    @Test
    fun an_entry_still_on_the_stack_runs_no_exit_and_one_popped_runs_it_once() {
        val exits = ViewerExits()
        val ran = mutableListOf<String>()
        exits.register("overlay:a") { ran.add("a") }
        var stack = setOf("overlay:a")
        exits.onStack = { it in stack }
        // Covered by a page: its content leaves composition, but it was not popped.
        runBlocking { exits.leave("overlay:a") }
        assertEquals(emptyList<String>(), ran)
        // Popped.
        stack = emptySet()
        runBlocking { exits.leave("overlay:a") }
        assertEquals(listOf("a"), ran)
        // Nothing is left to run twice.
        runBlocking { exits.leave("overlay:a") }
        assertEquals(listOf("a"), ran)
    }

    @Test
    fun an_unregistered_exit_does_not_run_and_a_replaced_one_is_not_removed_by_the_old() {
        val exits = ViewerExits()
        val ran = mutableListOf<String>()
        val old: suspend () -> Unit = { ran.add("old") }
        val new: suspend () -> Unit = { ran.add("new") }
        exits.register("k", old)
        exits.register("k", new)
        exits.unregister("k", old)
        runBlocking { exits.leave("k") }
        assertEquals(listOf("new"), ran)
        runBlocking { exits.leave("other") }
        assertEquals(listOf("new"), ran)
    }
}
