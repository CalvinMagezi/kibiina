package org.kibiina.app

import org.junit.Assert.assertEquals
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.kibiina.app.logic.Device
import org.kibiina.app.logic.Fix
import org.kibiina.app.logic.HomeState
import org.kibiina.app.logic.Level
import org.kibiina.app.logic.Record
import org.kibiina.app.logic.Seen14
import org.kibiina.app.logic.WordList
import org.kibiina.app.logic.closed
import org.kibiina.app.logic.correction
import org.kibiina.app.logic.freshness
import org.kibiina.app.logic.lastAdmin
import org.kibiina.app.logic.notSent
import org.kibiina.app.logic.oddDate
import org.kibiina.app.logic.problems
import org.kibiina.app.logic.sampleSize
import org.kibiina.app.logic.sentence
import org.kibiina.app.logic.shrunk
import org.kibiina.app.logic.tooLong
import org.kibiina.app.logic.wordsToAsk

private const val DAY = 86_400_000L
private const val NOW = 1_800_000_000_000L

private fun home(
    safe: Boolean = true,
    reasons: Set<String> = emptySet(),
    unsent: Long = 0,
    copies: Long = 3,
    admin: Boolean = true,
    unsentSinceMs: Long = 0,
    wordsTestedMs: Long? = NOW - DAY,
    circleSinceMs: Long = NOW - DAY,
) = HomeState(safe, reasons, unsent, copies, admin, false, unsentSinceMs, wordsTestedMs, circleSinceMs)

private fun record(id: String, author: String = "me", text: String = "Milk: 24 litres", ms: Long = NOW) =
    Record(id, author, author, ms, "app.note", text, null)

class HomeSentenceTest {
    @Test
    fun safeIsSaidOnlyWhenTheEngineSaysSoAndNothingElseHolds() {
        assertEquals("screen.home.safe", sentence(home(), NOW).key)
        val unknown = sentence(home(safe = false), NOW)
        assertEquals(Level.WARN, unknown.level)
        assertTrue(unknown.key != "screen.home.safe")
    }

    @Test
    fun theWorstProblemIsShownFirst() {
        val s = home(safe = false, reasons = setOf("disk_low", "clock_wrong"), unsent = 4, copies = 1)
        assertEquals(
            listOf("screen.home.full", "screen.home.only_copy", "screen.home.clock", "screen.home.waiting"),
            problems(s, NOW).map { it.key },
        )
    }

    @Test
    fun recordsThatWaitAWeekBecomeSerious() {
        val new = sentence(home(safe = false, unsent = 1, unsentSinceMs = NOW - DAY), NOW)
        assertEquals("screen.home.waiting", new.key)
        val old = sentence(home(safe = false, unsent = 1, unsentSinceMs = NOW - 8 * DAY), NOW)
        assertEquals("screen.home.waiting_long", old.key)
        assertEquals(Fix.SEND_NOW, old.fix)
    }

    @Test
    fun onlyThoseWhoLookAfterTheCircleAreAskedToCheckTheWords() {
        val stale = home(safe = false, reasons = setOf("words_test_old"), wordsTestedMs = NOW - 40 * DAY)
        assertEquals("screen.home.words_check", sentence(stale, NOW).key)
        assertTrue(problems(stale.copy(admin = false), NOW).isEmpty())
        val never = home(wordsTestedMs = null, circleSinceMs = NOW - 100 * DAY)
        assertEquals("screen.home.words_very_old", sentence(never, NOW).key)
    }
}

class TypingTest {
    private val list = WordList(listOf("abandon", "ability", "able", "about", "above", "absent", "zoo"))

    @Test
    fun aWordIsKnownByItsFirstFourLetters() {
        assertEquals("able", list.resolve("able"))
        assertEquals("abandon", list.resolve(" ABAN "))
        assertNull(list.resolve("ab"))
        assertNull(list.resolve("abc"))
        assertNull(list.resolve("abo"))
        assertNull(list.resolve("xylophone"))
    }

    @Test
    fun aSlipOfTheHandIsOfferedTheNearestWord() {
        assertEquals("abandon", list.nearest("abandom").first())
        assertTrue(list.nearest("qqqqqqqq").isEmpty())
        assertEquals(listOf("about", "above"), list.suggest("abo"))
    }

    @Test
    fun threeDifferentWordsAreAskedInOrder() {
        val asked = wordsToAsk { it - 1 }
        assertEquals(listOf(6, 7, 8), asked)
        assertEquals(3, wordsToAsk { 0 }.toSet().size)
    }
}

class RecordRulesTest {
    @Test
    fun aRecordFromTheFutureLooksWrong() {
        assertTrue(oddDate(NOW + 2 * DAY, NOW))
        assertTrue(!oddDate(NOW + DAY / 2, NOW))
    }

    @Test
    fun aRecordWithNothingToShowIsSaidToBeClosed() {
        assertTrue(closed(record("a", text = "")))
        assertTrue(!closed(record("a")))
    }

    @Test
    fun theNewestOwnRecordsAreTheOnesNotSent() {
        val all = listOf(record("3", "other"), record("2"), record("1"))
        assertEquals(setOf("2"), notSent(all, "me", 1))
        assertEquals(setOf("2", "1"), notSent(all, "me", 9))
        assertTrue(notSent(all, "me", 0).isEmpty())
    }

    @Test
    fun aCorrectionQuotesWhatItCorrects() {
        val old = record("1", text = "Sold 5 litres\nto the shop")
        assertEquals("Correction of: 1 Jan “Sold 5 litres”\nSold 6 litres", correction("Correction of", old, "1 Jan", "Sold 6 litres"))
        val long = record("1", text = "x".repeat(100))
        assertTrue(correction("C", long, "d", "t").lineSequence().first().length < 80)
    }

    @Test
    fun aNoteTooLongForTheEngineIsRefusedFirst() {
        assertTrue(!tooLong("a".repeat(32 * 1024)))
        assertTrue(tooLong("é".repeat(17 * 1024)))
    }

    @Test
    fun aBigPictureIsReadSmallAndShrunk() {
        assertEquals(1, sampleSize(1600, 1200))
        assertEquals(2, sampleSize(4000, 3000))
        assertEquals(1600 to 1200, shrunk(4000, 3000))
        assertEquals(800 to 600, shrunk(800, 600))
    }
}

class PeopleRulesTest {
    private fun device(role: String, me: Boolean = false, seen: Long? = NOW) =
        Device("d", "Phone", role, me, false, seen, null)

    @Test
    fun theLastPersonLookingAfterTheCircleCannotBeRemoved() {
        val admin = device("admin")
        assertTrue(lastAdmin(listOf(admin, device("writer")), admin))
        assertTrue(!lastAdmin(listOf(admin, device("admin")), admin))
    }

    @Test
    fun aDeviceNotSeenForTwoWeeksIsNotAFreshCopy() {
        assertEquals(Seen14.FRESH, freshness(device("writer"), NOW))
        assertEquals(Seen14.STALE, freshness(device("writer", seen = NOW - 15 * DAY), NOW))
        assertEquals(Seen14.NEVER, freshness(device("writer", seen = null), NOW))
        assertEquals(Seen14.FRESH, freshness(device("writer", me = true, seen = null), NOW))
    }
}
