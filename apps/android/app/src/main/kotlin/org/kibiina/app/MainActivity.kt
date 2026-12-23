package org.kibiina.app

import android.app.Activity
import android.os.Bundle
import android.widget.TextView
import java.io.File
import java.util.concurrent.TimeUnit
import kotlin.concurrent.thread

/**
 * The first build of the app: it starts the engine once and shows what it said, which proves on a
 * real phone that the engine shipped for that processor runs. The real screens replace this.
 */
class MainActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val text = TextView(this)
        val pad = (24 * resources.displayMetrics.density).toInt()
        text.setPadding(pad, pad, pad, pad)
        text.textSize = 18f
        text.fitsSystemWindows = true
        setContentView(text)
        thread {
            val (ok, said) = startEngine()
            val message = if (ok) R.string.engine_works else R.string.engine_broken
            runOnUiThread { text.text = getString(message, said) }
        }
    }

    private fun startEngine(): Pair<Boolean, String> = try {
        val program = File(applicationInfo.nativeLibraryDir, "libkibiina.so")
        val process = ProcessBuilder(program.path, "--version").redirectErrorStream(true).start()
        // The answer is one short line, so the pipe cannot fill before the program ends.
        if (!process.waitFor(20, TimeUnit.SECONDS)) {
            process.destroyForcibly()
            false to "no answer"
        } else {
            val said = process.inputStream.bufferedReader().use { it.readText() }.trim()
            (process.exitValue() == 0) to said
        }
    } catch (e: Exception) {
        false to (e.message ?: e.javaClass.simpleName)
    }
}
