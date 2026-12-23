package org.kibiina.app.logic

import org.json.JSONArray
import org.json.JSONObject
import org.kibiina.app.engine.Asker
import org.kibiina.app.engine.EngineError
import org.kibiina.app.engine.Reply

/** The device being added: who joins, as far as its own screens are concerned. */
class JoinFlow(private val asker: Asker, private val changed: () -> Unit = {}) {
    enum class Stage { IDLE, CONNECTING, NUMBER, WAITING, COPYING, DONE, FAILED }

    var stage = Stage.IDLE
        private set
    var checkNumber: String? = null
        private set
    var circleName: String? = null
        private set
    var error: EngineError? = null
        private set
    var progress = Progress()
        private set
    private var target: Long? = null
    private var run = 0

    /** A code scanned or pasted, and what this phone is called. */
    fun start(ticket: String, deviceName: String) {
        reset(Stage.CONNECTING)
        val mine = run
        val params = JSONObject().put("ticket", ticket).put("device_name", deviceName)
        asker.request("join.start", params, { p -> if (mine == run) onProgress(p) }) { r -> if (mine == run) ended(r) }
    }

    /** The long code road: the invite that came back. */
    fun withInvite(code: String) {
        reset(Stage.COPYING)
        val mine = run
        asker.request("join.with_invite", JSONObject().put("invite_code", code), { p -> if (mine == run) onProgress(p) }) { r ->
            if (mine == run) ended(r)
        }
    }

    /** `pair.check_number`: both screens now show it. */
    fun onEvent(name: String, params: JSONObject) {
        if (name != "pair.check_number" || stage != Stage.CONNECTING) return
        target = params.longOrNull("for")
        checkNumber = params.optString("check_number")
        stage = Stage.NUMBER
        changed()
    }

    /** The person says whether the numbers match. */
    fun confirm(same: Boolean) {
        val id = target ?: return
        if (stage != Stage.NUMBER) return
        asker.request("join.confirm", JSONObject().put("target", id).put("same", same)) { r ->
            if (r is Reply.Failed && stage == Stage.WAITING) fail(r.error)
        }
        if (same) {
            stage = Stage.WAITING
            changed()
        } else {
            run++
            fail(EngineError("code.wrong_number"))
        }
    }

    /** A join that was waiting when the app was closed (`join.state`). */
    fun resume() {
        if (stage != Stage.IDLE) return
        asker.request("join.state") { r ->
            if (stage == Stage.IDLE && r is Reply.Ok && r.result.optBoolean("waiting")) {
                checkNumber = r.result.stringOrNull("check_number")
                stage = Stage.WAITING
                changed()
            }
        }
    }

    fun cancel() {
        if (stage == Stage.IDLE) return
        asker.request("join.cancel") {}
        reset(Stage.IDLE)
    }

    fun clear() = reset(Stage.IDLE)

    private fun reset(to: Stage) {
        run++
        stage = to
        checkNumber = null
        circleName = null
        error = null
        progress = Progress()
        target = null
        changed()
    }

    private fun onProgress(p: JSONObject) {
        progress = progress.take(p)
        when (progress.step) {
            "wait_approval" -> if (stage != Stage.DONE) stage = Stage.WAITING
            "fetch", "check", "write" -> stage = Stage.COPYING
        }
        changed()
    }

    private fun ended(r: Reply) {
        when (r) {
            is Reply.Ok -> {
                circleName = r.result.optString("circle_name")
                stage = Stage.DONE
                changed()
            }
            is Reply.Failed -> fail(r.error)
        }
    }

    private fun fail(e: EngineError) {
        error = e
        stage = Stage.FAILED
        changed()
    }
}

/** A code this device shows, and who asked to come in with it. */
class InviteFlow(private val asker: Asker, private val changed: () -> Unit = {}) {
    enum class Stage { IDLE, STARTING, SHOWING, ASKED, APPROVING, DONE, ENDED, FAILED }

    data class Request(val id: String, val name: String, val checkNumber: String)

    var stage = Stage.IDLE
        private set
    var role = "writer"
    var inviteId: String? = null
        private set
    var ticket: String? = null
        private set
    var qrRows: List<String> = emptyList()
        private set
    var expiresMs = 0L
        private set
    var asked: Request? = null
        private set

    /** Why a code finished with nobody in (`pair.ended`). */
    var endedWhy: String? = null
        private set
    var error: EngineError? = null
        private set
    var progress = Progress()
        private set
    private var run = 0

    fun start() {
        reset(Stage.STARTING)
        val mine = run
        asker.request("invite.start", JSONObject().put("role", role)) { r ->
            if (mine != run) {
                // Left before the code came: take it down again.
                if (r is Reply.Ok) cancelId(r.result.optString("invite_id"))
                return@request
            }
            when (r) {
                is Reply.Ok -> {
                    inviteId = r.result.optString("invite_id")
                    ticket = r.result.optString("ticket")
                    qrRows = r.result.optJSONArray("qr_rows").strings()
                    expiresMs = r.result.optLong("expires_ms")
                    stage = Stage.SHOWING
                }
                is Reply.Failed -> fail(r.error)
            }
            changed()
        }
    }

    fun onEvent(name: String, params: JSONObject) {
        if (name != "pair.request" && name != "pair.ended") return
        if (params.optString("invite_id") != inviteId || inviteId == null) return
        if (name == "pair.request" && stage == Stage.SHOWING) {
            asked = Request(params.optString("request_id"), params.optString("device_name"), params.optString("check_number"))
            stage = Stage.ASKED
            changed()
        } else if (name == "pair.ended" && (stage == Stage.SHOWING || stage == Stage.ASKED)) {
            endedWhy = params.optString("why")
            stage = Stage.ENDED
            changed()
        }
    }

    fun approve() {
        val request = asked ?: return
        if (stage != Stage.ASKED) return
        stage = Stage.APPROVING
        val mine = run
        changed()
        asker.request("invite.approve", JSONObject().put("request_id", request.id), { p ->
            if (mine == run) {
                progress = progress.take(p)
                changed()
            }
        }) { r ->
            if (mine != run) return@request
            when (r) {
                is Reply.Ok -> {
                    stage = Stage.DONE
                    changed()
                }
                is Reply.Failed -> {
                    fail(r.error)
                    changed()
                }
            }
        }
    }

    fun refuse() {
        val request = asked ?: return
        asker.request("invite.refuse", JSONObject().put("request_id", request.id)) {}
        cancel()
    }

    /** Leaving the screen ends the code. */
    fun cancel() {
        val id = inviteId
        if (id != null && stage != Stage.DONE) cancelId(id)
        reset(Stage.IDLE)
    }

    private fun cancelId(id: String) = asker.request("invite.cancel", JSONObject().put("invite_id", id)) {}

    private fun reset(to: Stage) {
        run++
        stage = to
        inviteId = null
        ticket = null
        qrRows = emptyList()
        expiresMs = 0
        asked = null
        endedWhy = null
        error = null
        progress = Progress()
        changed()
    }

    private fun fail(e: EngineError) {
        error = e
        stage = Stage.FAILED
    }
}

fun JSONArray?.strings(): List<String> = if (this == null) emptyList() else (0 until length()).map { getString(it) }

fun JSONArray?.objects(): List<JSONObject> = if (this == null) emptyList() else (0 until length()).map { getJSONObject(it) }
