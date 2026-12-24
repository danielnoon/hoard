package dev.beaw.hoard.ui

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNotEquals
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
        val make = { asked: Asked -> "${asked.url} ${++made}" }
        assertEquals(bare, held.of(bare, make).first)
        // The same request again is the same picture; the same URL with a new header is another.
        assertEquals("${bare.url} 1", held.of(bare, make).second)
        assertEquals(withToken to "${bare.url} 2", held.of(withToken, make))
        // Shown, it is not loaded again for a new address.
        held.shown = true
        assertEquals(withToken to "${bare.url} 2", held.of(Asked("http://100.64.0.1:4673$path", token), make))
        assertEquals(2, made)
    }
}
