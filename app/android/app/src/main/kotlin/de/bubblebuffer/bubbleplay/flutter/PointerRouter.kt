package de.bubblebuffer.bubbleplay.flutter

/** The `bubbleplay/pointer` calls (touch mode, pointer speed, zoom), away from the Flutter classes. */
internal class PointerRouter(private val input: StreamInput) {
    fun handle(method: String, args: Map<String, Any?>?): Any? {
        val value = args?.get("value")
        when (method) {
            "direct" -> input.setDirect(value == true)
            "speed" -> (value as? Number)?.let { input.setSpeed(it.toInt()) }
            "tapToClick" -> input.setTapToClick(value == true)
            "area" -> input.area(num(args?.get("width")), num(args?.get("height")))
            "zoomBy" -> (value as? Number)?.let { input.zoomBy(it.toDouble()) }
            "resetZoom" -> input.resetZoom()
            else -> return StreamChannelRouter.NOT_IMPLEMENTED
        }
        return null
    }

    private fun num(value: Any?): Double = (value as? Number)?.toDouble() ?: 0.0

    companion object {
        /** The payloads Dart gets, as `settings` and `view`. */
        fun map(settings: PointerSettings): Map<String, Any> = mapOf(
            "direct" to settings.direct,
            "speed" to settings.speed,
            "tapToClick" to settings.tapToClick,
        )

        fun map(view: PointerView): Map<String, Any> = mapOf(
            "zoom" to view.zoom.toDouble(),
            "x" to view.x.toDouble(),
            "y" to view.y.toDouble(),
            "cursorX" to view.cursorX.toDouble(),
            "cursorY" to view.cursorY.toDouble(),
            "shown" to view.shown,
            "kind" to view.kind.wireId,
        )
    }
}
