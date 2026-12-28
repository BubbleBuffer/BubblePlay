# The emulator update run installs the debug instrumentation test APK beside this shrunk release app.
# The test APK runs in this process, and the app's class loader takes its shared runtime libraries (Kotlin,
# AndroidX) from the app. Keep those libraries whole for that test-only build so the test runner can call them.
-keep class kotlin.** { *; }
-keep class kotlinx.** { *; }
-keep class org.jetbrains.** { *; }
-keep class androidx.** { *; }
