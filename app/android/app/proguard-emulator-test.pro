# The emulator update run installs the debug instrumentation test APK beside this shrunk release app.
# The test APK runs in this process, and the app's class loader takes its shared runtime libraries (Kotlin,
# AndroidX) and the app's classes from the app. Keep those whole for that test-only build so the test can call them;
# the published release build does not include this rule.
-keep class kotlin.** { *; }
-keep class kotlinx.** { *; }
-keep class org.jetbrains.** { *; }
-keep class androidx.** { *; }
-keep class de.bubblebuffer.** { *; }
