package dev.beaw.hoard.ui

import android.content.ContextWrapper
import coil3.network.httpHeaders
import coil3.request.CachePolicy
import coil3.request.ImageRequest
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
import org.junit.Assert.assertSame
import org.junit.Assert.assertTrue
import org.junit.Test

/** How pictures are asked for at an address that changes (docs/design/android.md, "Network"). */
class PicturesTest {
    private val path = "/api/items/1/files/b3:ab/thumbnails/256"
    private val token = listOf("authorization" to "Bearer t")

    @Test
    fun one_file_has_one_key_at_two_addresses_and_two_libraries_files_have_two() {
        val key = pictureKey("lounge", "http://10.0.0.5:4673$path")
        assertEquals(key, pictureKey("lounge", "http://100.64.0.1:4673$path"))
        assertEquals(key, pictureKey("lounge", "http://hoard.example/under/a/path$path"))
        assertNotEquals(key, pictureKey("studio", "http://10.0.0.5:4673$path"))
        assertNotEquals(key, pictureKey("lounge", "http://10.0.0.5:4673/api/items/2/files/b3:ab/thumbnails/256"))
    }

    @Test
    fun a_picture_follows_the_whole_request_until_it_is_shown() {
        val held = HeldPicture<String>()
        val bare = Asked("http://10.0.0.5:4673$path", emptyList())
        val withToken = bare.copy(headers = token)
        assertFalse(bare.authorized)
        assertTrue(withToken.authorized)
        var made = 0
        val make = { ask: Ask -> "${ask.asked.url} ${++made}" }
        assertEquals(Ask(bare), held.of(Ask(bare), make).first)
        // The same request again is the same picture; the same URL with a new header is another.
        assertEquals("${bare.url} 1", held.of(Ask(bare), make).second)
        assertEquals(Ask(withToken) to "${bare.url} 2", held.of(Ask(withToken), make))
        // Shown, it is not loaded again for a new address.
        held.shown = true
        assertEquals(Ask(withToken) to "${bare.url} 2", held.of(Ask(Asked("http://100.64.0.1:4673$path", token)), make))
        assertEquals(2, made)
    }

    private fun at(host: String, token: String? = null) = Asked(
        "http://$host:4673$path",
        token?.let { listOf("authorization" to "Bearer $it") }.orEmpty(),
    )

    @Test
    fun a_picture_not_shown_is_made_again_for_the_same_request_given_after_one_without_the_token() {
        val held = HeldPicture<Int>()
        var made = 0
        val make = { _: Ask -> ++made }
        assertEquals(1, held.of(Ask(at("10.0.0.5", "t"), 0), make).second)
        assertEquals(1, held.of(Ask(at("10.0.0.5", "t"), 0), make).second)
        // One without the token came and went with nothing drawn: only the count says so.
        assertEquals(2, held.of(Ask(at("10.0.0.5", "t"), 1), make).second)
    }

    /** A context that is only kept: the stubs a host test has do nothing. */
    private val context = ContextWrapper(null)

    @Test
    fun a_picture_without_the_token_is_answered_by_the_caches_alone() {
        assertEquals(CachePolicy.DISABLED, pictureRequest(context, "lounge", at("10.0.0.5")).build().networkCachePolicy)
        assertEquals(CachePolicy.ENABLED, pictureRequest(context, "lounge", at("10.0.0.5", "t")).build().networkCachePolicy)
    }

    @Test
    fun a_shown_picture_asked_for_again_is_sent_as_the_newest_request_has_it() {
        val held = HeldPicture<ImageRequest>()
        val make = { ask: Ask -> pictureRequest(context, "lounge", ask.asked, held::newest).build() }
        val built = held.of(Ask(at("10.0.0.5", "old")), make).second
        held.shown = true
        fun ImageRequest.sends() = Triple(data, httpHeaders["authorization"], networkCachePolicy)
        assertEquals(Triple(at("10.0.0.5").url, "Bearer old", CachePolicy.ENABLED), built.asSent().sends())

        assertSame(built, held.of(Ask(at("100.64.0.1", "new")), make).second)
        val moved = built.asSent()
        assertEquals(Triple(at("100.64.0.1").url, "Bearer new", CachePolicy.ENABLED), moved.sends())
        assertEquals(Ask(at("100.64.0.1", "new")), moved.sent)
        assertEquals(built.memoryCacheKey, moved.memoryCacheKey)
        assertEquals(built.diskCacheKey, moved.diskCacheKey)

        held.of(Ask(at("100.64.0.1"), 1), make)
        assertEquals(Triple(at("100.64.0.1").url, null, CachePolicy.DISABLED), built.asSent().sends())
    }
}
