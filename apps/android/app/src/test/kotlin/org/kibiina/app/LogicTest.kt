package org.kibiina.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.kibiina.app.engine.Secret
import org.kibiina.app.logic.DeviceSecret
import org.kibiina.app.logic.Maker
import org.kibiina.app.logic.Memory
import org.kibiina.app.logic.PhoneState
import org.kibiina.app.logic.Sealer
import org.kibiina.app.logic.Seen
import org.kibiina.app.logic.Words
import org.kibiina.app.logic.Installed
import org.kibiina.app.logic.apkFits
import org.kibiina.app.logic.folderPath
import org.kibiina.app.logic.installed
import org.kibiina.app.logic.isUpdateFile
import org.kibiina.app.logic.timedNotices
import org.kibiina.app.logic.updateState
import org.json.JSONObject
import java.io.File
import java.nio.file.Files

/** A key store that can be made to lose its key or to give back nonsense. */
private class FakeSealer : Sealer {
    var key = 0x5a
    var broken = false

    override fun seal(plain: ByteArray) = byteArrayOf(key.toByte()) + plain.map { (it.toInt() xor key).toByte() }

    override fun open(blob: ByteArray): ByteArray {
        check(blob[0] == key.toByte()) { "the key is gone" }
        val plain = blob.drop(1).map { (it.toInt() xor key).toByte() }.toByteArray()
        return if (broken) ByteArray(32) else plain
    }
}

class DeviceSecretTest {
    private val dir = Files.createTempDirectory("kibiina-secret").toFile()
    private val blob = File(dir, "device-secret")
    private val deviceKey = File(dir, "home/device.key")
    private val sealer = FakeSealer()
    private var next = 1

    private fun get() = DeviceSecret(blob, deviceKey, sealer) { it.fill(next++.toByte()) }.get()

    private fun sealTheKeyFile() {
        deviceKey.parentFile!!.mkdirs()
        deviceKey.writeText("kibiina-sealed-key-1 aa bb\n")
    }

    @Test
    fun theSameSecretEveryTime() {
        val first = get()
        assertEquals(Secret.Key("01".repeat(32)), first)
        sealTheKeyFile()
        assertEquals(first, get())
        dir.deleteRecursively()
    }

    @Test
    fun aLostKeyIsNeverReplacedOnceSomethingIsSealed() {
        get()
        sealTheKeyFile()
        sealer.key = 1
        assertEquals(Secret.Lost, get())
        assertTrue("kept, in case the key store comes back", blob.exists())
        blob.delete()
        assertEquals(Secret.Lost, get())
        dir.deleteRecursively()
    }

    @Test
    fun aLostKeyIsMadeAgainWhileNothingIsSealed() {
        get()
        sealer.key = 1
        assertEquals(Secret.Key("02".repeat(32)), get())
        dir.deleteRecursively()
    }

    @Test
    fun aBrokenKeyStoreIsNotTrusted() {
        sealer.broken = true
        assertEquals(Secret.Unsealed, get())
        assertFalse(blob.exists())
        dir.deleteRecursively()
    }
}

class LogicTest {
    @Test
    fun wordsFillGapsAndFallBackToEnglish() {
        val english = mapOf("a" to "Waiting: {count}", "b" to "Only English", "error.internal" to "Broke", "error.disk.full" to "Free {needed_bytes}")
        val words = Words(english, mapOf("a" to "Birindiridde: {count}"))
        assertEquals("Birindiridde: 3", words["a", "count" to 3])
        assertEquals("Only English", words["b"])
        assertEquals("Broke", words.error("something.new"))
        assertEquals("Free 2.5 MB", words.error("disk.full", mapOf("needed_bytes" to 2_500_000)))
        assertEquals("12 KB", Words.size(11_001))
        assertEquals("3 GB", Words.size(3_000_000_000))
    }

    @Test
    fun aWakeUpRoundKeepsThePersonsChoices() {
        val mobile = PhoneState(network = "mobile", metered = true)
        assertTrue(mobile.mayTransfer(wifiOnly = false, paused = false))
        assertFalse(mobile.mayTransfer(wifiOnly = true, paused = false))
        assertFalse(mobile.mayTransfer(wifiOnly = false, paused = true))
        assertFalse(PhoneState(network = "none").mayTransfer(wifiOnly = false, paused = false))
        assertFalse(PhoneState(network = "wifi", metered = true).mayTransfer(wifiOnly = true, paused = false))
        assertTrue(PhoneState(network = "wifi").mayTransfer(wifiOnly = true, paused = false))
        assertEquals(40, PhoneState(batteryPercent = 47).coarse().batteryPercent)
    }

    @Test
    fun theMakersThatCloseAppsAreRecognised() {
        assertEquals(Maker.SAMSUNG, Maker.of("samsung", "samsung"))
        assertEquals(Maker.XIAOMI, Maker.of("Xiaomi", "Redmi"))
        assertEquals(Maker.TRANSSION, Maker.of("TECNO MOBILE LIMITED", "TECNO"))
        assertEquals(Maker.TRANSSION, Maker.of("INFINIX", "Infinix"))
        assertNull(Maker.of("Google", "google"))
    }

    @Test
    fun eachNoticeIsShownOnceUntilItsCauseClears() {
        val day = 86_400_000L
        val seen = Seen(true, true, unsent = 2, keeperLinked = true, keeperReachable = false, keeperOkMs = null, wordsTestedMs = null)
        var (show, memory) = timedNotices(seen, Memory(), 1_000)
        assertTrue(show.isEmpty())
        timedNotices(seen, memory, 1_000 + day).let { show = it.first; memory = it.second }
        assertEquals(listOf("screen.notify.keeper_away"), show)
        timedNotices(seen, memory, 1_000 + 7 * day).let { show = it.first; memory = it.second }
        assertEquals(setOf("screen.notify.unsent", "screen.notify.words"), show.toSet())
        assertTrue(timedNotices(seen, memory, 1_000 + 8 * day).first.isEmpty())
        val fine = seen.copy(unsent = 0, keeperReachable = true, wordsTestedMs = 5)
        memory = timedNotices(fine, memory, 1_000 + 9 * day).second
        assertTrue(memory.shown.isEmpty())
        assertEquals(Memory(), timedNotices(fine.copy(hasCircle = false), memory, 0).second)
    }

    @Test
    fun onlyRealFoldersCanBeKept() {
        val own = "com.android.externalstorage.documents"
        val primary = "/storage/emulated/0"
        assertEquals("$primary/Documents/farm", folderPath(own, "primary:Documents/farm", primary))
        assertEquals("/storage/1A2B-3C4D/photos", folderPath(own, "1A2B-3C4D:photos", primary))
        assertNull(folderPath(own, "primary:", primary))
        assertNull(folderPath(own, "primary:a/../..", primary))
        assertNull(folderPath(own, "home:notes", primary))
        assertNull(folderPath("com.example.cloud.documents", "primary:a", primary))
    }

    @Test
    fun onlyTheSignedNewerBuildOfThisAppIsHandedToAndroid() {
        assertTrue(apkFits("org.kibiina.app", 10, "org.kibiina.app", 12, 12))
        assertFalse(apkFits("org.kibiina.app", 10, "org.example.other", 12, 12))
        assertFalse(apkFits("org.kibiina.app", 10, null, 12, 12))
        assertFalse(apkFits("org.kibiina.app", 10, "org.kibiina.app", 10, 10))
        assertFalse(apkFits("org.kibiina.app", 10, "org.kibiina.app", 11, 12))
    }

    @Test
    fun whatAndroidAnswersDecidesWhatIsDone() {
        assertEquals(Installed.ASK, installed(-1))
        assertEquals(Installed.DECLINED, installed(3))
        assertEquals(Installed.SPACE, installed(6))
        for (bad in listOf(4, 5, 7)) assertEquals(Installed.BAD, installed(bad))
        assertEquals(Installed.FAILED, installed(1))
    }

    @Test
    fun theUpdateStateIsReadAndFilesAreToldApart() {
        val found = updateState(JSONObject("""{"state":"found","build":3,"version":4,"bytes":9}"""))
        assertTrue(found.newer)
        assertEquals(4L, found.version)
        assertFalse(updateState(JSONObject("""{"state":"none","build":3}""")).newer)
        assertTrue(isUpdateFile("Kibiina-1060.KIBAPP"))
        assertFalse(isUpdateFile("farm.circle"))
        assertFalse(isUpdateFile("milk-log-2.kibapp"))
        assertFalse(isUpdateFile(null))
    }
}
