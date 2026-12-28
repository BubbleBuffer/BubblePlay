package de.bubblebuffer.bubbleplay.flutter

import de.bubblebuffer.bubbleplay.input.Shortcuts

/** The `bubbleplay/keys` method calls of the key bar, away from the Flutter classes. */
internal class KeysRouter(
    private val keys: SessionKeys,
    private val soft: SoftInput,
    /** The phone's clipboard as text; null or empty when it holds none. */
    private val clipboard: () -> String?,
    /** Sends a picture or file on the clipboard to be pasted; false when it holds text. */
    private val pasteFile: () -> Boolean = { false },
    /** The words of a string resource. */
    private val text: (Int) -> String = { "" },
) {
    /** What the bar draws; sent as `state` whenever it changes. */
    fun state(): Map<String, Any> = mapOf(
        "keyboard" to soft.shown,
        "latched" to keys.latched.toList(),
        "locked" to keys.locked.toList(),
    )

    fun handle(method: String, args: Map<String, Any?>?): Any? {
        when (method) {
            "keyboard" -> soft.show(args?.get("show") == true)
            "key" -> keys.barKey(args?.get("code") as? String ?: "", args?.get("phase") as? String ?: "")
            "modifier" -> keys.setModifier(args?.get("code") as? String ?: "", args?.get("state") as? String ?: "")
            "shortcuts" -> return Shortcuts.ALL.map { chord ->
                mapOf("label" to text(chord.label), "keys" to (chord.mods + chord.key).map(Shortcuts::keyName))
            }
            "shortcut" -> keys.shortcut((args?.get("index") as? Number)?.toInt() ?: -1)
            "clear" -> keys.releaseModifiers()
            "paste" -> {
                if (pasteFile()) {
                    soft.resetContext()
                    return "sent"
                }
                val text = clipboard()
                return if (text.isNullOrEmpty()) "empty" else if (keys.paste(text)) "sent" else "failed"
            }
            else -> return StreamChannelRouter.NOT_IMPLEMENTED
        }
        return null
    }
}
