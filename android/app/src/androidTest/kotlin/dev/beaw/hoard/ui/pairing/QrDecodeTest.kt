package dev.beaw.hoard.ui.pairing

import android.graphics.BitmapFactory
import androidx.test.platform.app.InstrumentationRegistry
import org.junit.Assert.assertEquals
import org.junit.Test
import zxingcpp.BarcodeReader

/**
 * zxing-cpp decodes a QR image of a pairing link to the same text. The image,
 * `assets/pairing-link.png`, is the link below drawn by the `qrcode` crate (error
 * correction M, 8 px a module, a 4-module border), written as an 8-bit greyscale PNG.
 */
class QrDecodeTest {
    private val link = "hoard://pair?at=http%3A%2F%2F10.0.0.5%3A4673&code=" + "ab".repeat(16)

    @Test
    fun decodes_a_pairing_link_from_its_qr_image() {
        val bitmap = InstrumentationRegistry.getInstrumentation().context.assets
            .open("pairing-link.png").use { BitmapFactory.decodeStream(it) }
        val reader = BarcodeReader(BarcodeReader.Options(formats = setOf(BarcodeReader.Format.QR_CODE)))
        assertEquals(listOf(link), reader.read(bitmap).map { it.text })
    }
}
