import java.util.Properties

plugins {
    id("com.android.application")
    // The Flutter Gradle Plugin must be applied after the Android and Kotlin Gradle plugins.
    id("dev.flutter.flutter-gradle-plugin")
}

// Release signing material is never committed. Same source as the native app (android/): the
// keystore dir's keystore.properties; BP_KEYSTORE_DIR overrides the dir. Without it the
// release APK is built unsigned (never debug-signed); the publish host signs it.
val keystoreDir = File(
    System.getenv("BP_KEYSTORE_DIR")
        ?: File(System.getenv("LOCALAPPDATA") ?: System.getProperty("user.home"), "BubblePlay/android-keystore").path,
)
val keystoreProps = Properties().apply {
    val file = File(keystoreDir, "keystore.properties")
    if (file.isFile) file.inputStream().use { load(it) }
}

android {
    namespace = "de.bubblebuffer.bubbleplay.flutter"
    compileSdk = flutter.compileSdkVersion
    ndkVersion = flutter.ndkVersion

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    defaultConfig {
        // The id of the native app that came before: this app installs over it and keeps its data. The key, the
        // PC list and the settings are read by the same classes from the same places (docs/architecture/device-keys.md).
        applicationId = "de.bubblebuffer.bubbleplay"
        testInstrumentationRunner = "androidx.test.runner.AndroidJUnitRunner"
        // You can update the following values to match your application needs.
        // For more information, see: https://flutter.dev/to/review-gradle-config.
        minSdk = 29
        targetSdk = flutter.targetSdkVersion
        // Uses the version code from pubspec.yaml. When using split APKs, 1000 * ABI_VERSION
        // is added automatically by Flutter. (https://developer.android.com/studio/build/configure-apk-splits#configure-APK-versions)
        // You can force using the value of versionCode by specifying the `-P force-version-code-ignoring-abi=true`
        // flag during build.
        versionCode = flutter.versionCode
        versionName = flutter.versionName
    }

    signingConfigs {
        if (keystoreProps.getProperty("storeFile") != null) {
            create("release") {
                storeFile = File(keystoreDir, keystoreProps.getProperty("storeFile"))
                storePassword = keystoreProps.getProperty("storePassword")
                keyAlias = keystoreProps.getProperty("keyAlias")
                keyPassword = keystoreProps.getProperty("keyPassword")
            }
        }
    }

    buildTypes {
        release {
            // Never the debug key: unsigned unless the release keystore is supplied. The
            // published APK is signed on linux01 (apk-publish).
            signingConfig = signingConfigs.findByName("release")
            // Not R8-tested with the Kotlin core (BouncyCastle, OkHttp): ship it unshrunk.
            isMinifyEnabled = false
            isShrinkResources = false
        }
    }
}

kotlin {
    compilerOptions {
        jvmTarget = org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17
    }
}

flutter {
    source = "../.."
}

// The Kotlin core (keys, auth, pcs, pairing, and for the stream: net, media, input, protocol, files) is
// compiled from the native app's source tree. A Sync task stages only the packages the app
// contract needs (the Kotlin compile task ignores include filters on shared source dirs);
// of ui only the classes that turn typing into
// PC input, the clipboard, shared files, the session's notification and the stored preferences are taken;
// everything else there (screens) is left out. The resources (R) they name are in NativeResources.kt.
// The staged copy is build output and
// is regenerated on every build.
val nativeCore = rootProject.file("../../android/app/src/main/java")
val stageNativeCore by tasks.registering(Sync::class) {
    from(nativeCore) {
        include(
            "de/bubblebuffer/bubbleplay/keys/**",
            "de/bubblebuffer/bubbleplay/auth/**",
            "de/bubblebuffer/bubbleplay/log/**",
            "de/bubblebuffer/bubbleplay/pcs/**",
            "de/bubblebuffer/bubbleplay/net/**",
            "de/bubblebuffer/bubbleplay/media/**",
            "de/bubblebuffer/bubbleplay/input/**",
            "de/bubblebuffer/bubbleplay/protocol/**",
            "de/bubblebuffer/bubbleplay/files/**",
            "de/bubblebuffer/bubbleplay/ui/FrozenFrame.kt",
            "de/bubblebuffer/bubbleplay/ui/Ime*.kt",
            "de/bubblebuffer/bubbleplay/ui/KeyboardInputView.kt",
            "de/bubblebuffer/bubbleplay/ui/LatchedKeySender.kt",
            "de/bubblebuffer/bubbleplay/ui/ModifierKeys.kt",
            "de/bubblebuffer/bubbleplay/ui/PendingShares.kt",
            "de/bubblebuffer/bubbleplay/ui/Prefs.kt",
            "de/bubblebuffer/bubbleplay/ui/RemoteClipboard.kt",
            "de/bubblebuffer/bubbleplay/ui/RemoteKeyRepeats.kt",
            "de/bubblebuffer/bubbleplay/ui/SessionService.kt",
        )
    }
    into(layout.buildDirectory.dir("nativeCore"))
}
android.sourceSets.getByName("main").java.srcDir(layout.buildDirectory.dir("nativeCore").get().asFile)
tasks.configureEach {
    if (name.startsWith("compile") && name.contains("Kotlin")) dependsOn(stageNativeCore)
    if (name.startsWith("ksp") || name.startsWith("lint") || name.endsWith("JavaWithJavac")) dependsOn(stageNativeCore)
}

dependencies {
    implementation("com.squareup.okhttp3:okhttp:4.12.0")
    implementation("org.bouncycastle:bcprov-jdk18on:1.86")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
    // The update run in an emulator (.github/workflows/android-update-emulator.yml); never part of the unit tests.
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
}

android.testOptions.unitTests.all {
    // The JVM tests read the shared contract fixtures in <repo>/app/test/fixtures.
    it.systemProperty("bubbleplay.contract", rootProject.file("../test/fixtures/contract").absolutePath)
}
