package org.kibiina.app.logic

/** What the app knows about the phone, as `host.state` carries it. */
data class PhoneState(
    val network: String = "other",
    val metered: Boolean = false,
    val onBattery: Boolean = false,
    val batteryPercent: Int? = null,
    val foreground: Boolean = false,
) {
    /**
     * Whether a round asked for by the wake up timer may run. The engine's own rounds apply the
     * same choices itself; this is for the rounds the app asks for while the phone sleeps.
     */
    fun mayTransfer(wifiOnly: Boolean, paused: Boolean): Boolean =
        !paused && network != "none" && !(wifiOnly && (metered || network == "mobile"))

    /** The battery moves in steps of ten, so that the engine is not told about every percent. */
    fun coarse(): PhoneState = copy(batteryPercent = batteryPercent?.let { it / 10 * 10 })
}

/** Phone makers known to close apps in the background, with their own settings to change. */
enum class Maker(val label: String, val key: String, val steps: Int) {
    SAMSUNG("Samsung", "samsung", 3),
    XIAOMI("Xiaomi", "xiaomi", 3),
    TRANSSION("Tecno, Infinix and itel", "tecno", 3),
    ;

    companion object {
        fun of(manufacturer: String, brand: String): Maker? {
            val names = "$manufacturer $brand".lowercase()
            return when {
                "samsung" in names -> SAMSUNG
                listOf("xiaomi", "redmi", "poco").any { it in names } -> XIAOMI
                listOf("tecno", "infinix", "itel").any { it in names } -> TRANSSION
                else -> null
            }
        }
    }
}
