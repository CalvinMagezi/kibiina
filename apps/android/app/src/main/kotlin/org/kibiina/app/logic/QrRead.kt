package org.kibiina.app.logic

import com.google.zxing.BinaryBitmap
import com.google.zxing.DecodeHintType
import com.google.zxing.PlanarYUVLuminanceSource
import com.google.zxing.ReaderException
import com.google.zxing.common.HybridBinarizer
import com.google.zxing.qrcode.QRCodeReader

/**
 * Reads a QR code from one camera frame, with no network (ADR-0053). Only the grey levels are
 * used, from the square in the middle of the frame. One thread at a time.
 */
class QrRead {
    private val reader = QRCodeReader()
    private val hints = mapOf(DecodeHintType.TRY_HARDER to true)

    /** [stride] is the number of bytes from one row of [grey] to the next. */
    fun read(grey: ByteArray, stride: Int, width: Int, height: Int): String? {
        val side = minOf(width, height)
        return try {
            val square = PlanarYUVLuminanceSource(
                grey, stride, height, (width - side) / 2, (height - side) / 2, side, side, false,
            )
            reader.decode(BinaryBitmap(HybridBinarizer(square)), hints).text
        } catch (_: ReaderException) {
            null
        } catch (_: RuntimeException) {
            // Anything can be in front of a camera; a picture the reader chokes on is no code.
            null
        } finally {
            reader.reset()
        }
    }
}

/** How light a frame is, 0 to 255, from a sample of its pixels. */
fun light(grey: ByteArray, stride: Int, width: Int, height: Int): Int {
    var sum = 0L
    var count = 0
    for (y in 0 until height step 16) {
        for (x in 0 until width step 16) {
            sum += grey[y * stride + x].toInt() and 0xff
            count++
        }
    }
    return if (count == 0) 0 else (sum / count).toInt()
}
