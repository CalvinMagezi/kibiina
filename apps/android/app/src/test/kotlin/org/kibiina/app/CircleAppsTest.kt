package org.kibiina.app

import org.json.JSONObject
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertNull
import org.junit.Assert.assertTrue
import org.junit.Test
import org.kibiina.app.logic.CircleApp
import org.kibiina.app.logic.boxOrigin
import org.kibiina.app.logic.isAppName
import org.kibiina.app.logic.looksLikeApp
import org.kibiina.app.logic.mayLoad
import org.kibiina.app.logic.publisherLines
import org.kibiina.app.logic.samePage

class CircleAppsTest {
    @Test
    fun theBoxReachesItsOwnAddressAndNothingElse() {
        val origin = boxOrigin("http://127.0.0.1:4123/#kibiina=00")!!
        assertEquals("http://127.0.0.1:4123", origin)
        assertTrue(samePage(origin, "http://127.0.0.1:4123/app.js"))
        assertTrue(mayLoad(origin, "data:image/png;base64,AA=="))
        assertTrue(mayLoad(origin, "blob:http://127.0.0.1:4123/1"))
        for (outside in listOf(
            "http://127.0.0.1:41230/",
            "http://127.0.0.1:4123@example.com/",
            "http://127.0.0.1:4123.example.com/",
            "https://example.com/",
            "file:///data/x",
            "content://x",
            "blob:https://example.com/1",
            "intent://x",
        )) {
            assertFalse(outside, mayLoad(origin, outside))
            assertFalse(outside, samePage(origin, outside))
        }
        // A page may not be navigated to data it made up.
        assertFalse(samePage(origin, "data:text/html,x"))
        for (bad in listOf("https://example.com/", "http://localhost:1/", "http://127.0.0.1/", "http://127.0.0.1:1@example.com/")) {
            assertNull(bad, boxOrigin(bad))
        }
    }

    @Test
    fun anAppLineIsReadAsTheEngineWritesIt() {
        val list = CircleApp.list(
            JSONObject(
                """{"apps":[{"app":"milk-log","state":"update","publisher":"aa","can_go_back":true,
                "version":2,"new_version":3,"bytes":900,"vouched":true,"sealed":true},
                {"app":"till","state":"unknown_publisher","publisher":"bb","can_go_back":false,"vouched":false}],
                "admin":true}""",
            ),
        )
        assertEquals(listOf("milk-log", "till"), list.map { it.name })
        assertTrue(list[0].added && list[0].runnable && list[0].vouched)
        assertEquals(3L, list[0].newVersion)
        assertFalse(list[1].added || list[1].runnable)
        assertNull(list[1].bytes)
        // An app that cannot send anything out is said to be one; any other is not.
        assertEquals("screen.apps.box", list[0].boxWords)
        assertEquals("screen.apps.box_page", list[1].boxWords)
    }

    @Test
    fun aPublisherCodeIsShownFourGroupsToALine() {
        val code = List(16) { "%04x".format(it) }.joinToString(" ")
        val lines = publisherLines(code)
        assertEquals(4, lines.size)
        assertEquals("0000  0001  0002  0003", lines[0])
    }

    @Test
    fun aShortcutNamesOnlyAnApp() {
        assertTrue(isAppName("milk-log"))
        for (bad in listOf("", "-a", "a-", "a--b", "A", "a b", "a/b", "a".repeat(49))) assertFalse(bad, isAppName(bad))
    }

    @Test
    fun anAppFileIsToldFromACircleFile() {
        assertTrue(looksLikeApp("\u0092\u0012kibiina-app-file/2".toByteArray(Charsets.ISO_8859_1)))
        assertFalse(looksLikeApp("circle/v0 bundle".toByteArray()))
    }
}
