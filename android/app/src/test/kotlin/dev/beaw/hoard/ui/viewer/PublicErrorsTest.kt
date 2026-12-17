package dev.beaw.hoard.ui.viewer

import androidx.media3.common.MediaItem
import androidx.media3.common.Player
import java.lang.reflect.Modifier
import java.lang.reflect.Proxy
import org.junit.Assert.assertEquals
import org.junit.Assert.assertTrue
import org.junit.Test

/**
 * The session's player passes on every listener callback ([PublicErrorsPlayer], [CutErrors]):
 * Kotlin's `by` would leave Player.Listener's Java default methods unforwarded, so each is
 * written out, and a callback Media3 adds must be too.
 */
class PublicErrorsTest {
    private val callbacks = Player.Listener::class.java.methods.filter { !Modifier.isStatic(it.modifiers) }

    @Test
    fun every_listener_callback_is_written_out() {
        val missing = callbacks.filter { method ->
            runCatching { CutErrors::class.java.getDeclaredMethod(method.name, *method.parameterTypes) }.isFailure
        }
        assertEquals(emptyList<String>(), missing.map { it.toString() })
    }

    @Test
    fun every_callback_whose_values_can_be_made_here_reaches_the_listener_as_it_came() {
        val heard = mutableListOf<Pair<String, List<Any?>>>()
        val listener = Proxy.newProxyInstance(javaClass.classLoader, arrayOf(Player.Listener::class.java)) { _, method, args ->
            heard.add(method.name to (args?.toList() ?: emptyList()))
            null
        } as Player.Listener
        val cut = CutErrors(listener) { it }
        // Most of Media3's values, and an error's cutting (a PlaybackException), need Android to
        // be made; those callbacks are each one line, written out (the test above), and the
        // emulator run covers them.
        val made = callbacks.filter { method -> method.parameterTypes.all { it in MADE_HERE } }
        assertTrue(made.size >= 20)
        for (method in made) {
            val args = method.parameterTypes.map { valueOf(it) }
            heard.clear()
            method.invoke(cut, *args.toTypedArray())
            assertEquals(method.toString(), listOf(method.name), heard.map { it.first })
            assertTrue(method.toString(), heard.single().second.zip(args).all { (got, given) -> got === given || (given !is Proxy && got == given) })
        }
    }

    private fun valueOf(type: Class<*>): Any? = when (type) {
        Int::class.javaPrimitiveType -> 3
        Long::class.javaPrimitiveType -> 5L
        Float::class.javaPrimitiveType -> 0.5f
        Boolean::class.javaPrimitiveType -> true
        List::class.java -> emptyList<Any>()
        // The one object a callback may be given as null.
        MediaItem::class.java -> null
        else -> error("Not made here: $type")
    }

    private companion object {
        val MADE_HERE = setOf(
            Int::class.javaPrimitiveType,
            Long::class.javaPrimitiveType,
            Float::class.javaPrimitiveType,
            Boolean::class.javaPrimitiveType,
            List::class.java,
            MediaItem::class.java,
        )
    }
}
