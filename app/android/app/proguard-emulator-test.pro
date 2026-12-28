# The emulator update run installs the debug instrumentation test APK beside this shrunk release app.
# The test APK shares this process and reads the app's Kotlin stdlib, so keep it whole for that test-only build.
-keep class kotlin.** { *; }
