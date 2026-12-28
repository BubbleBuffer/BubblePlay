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

// The emulator update workflow tests the shrunk release build with the runner's own debug key.
// Only that workflow passes this property; normal release builds stay unsigned without the release keystore.
val emulatorTestSigning = providers.gradleProperty("bpEmulatorTestSigning").orNull == "true"

// Robolectric's SDK jar (android-all, SDK 35). Robolectric 4.17 asks for exactly this version; a Robolectric or SDK
// bump must change it too (a stale one fails the offline test, naming the file). Gradle resolves it like any
// dependency, so CI's Gradle cache holds it and the tests never download it.
val robolectricSdk by configurations.creating {
    isCanBeConsumed = false
    isCanBeResolved = true
}
dependencies {
    robolectricSdk("org.robolectric:android-all-instrumented:15-robolectric-13954326-i7")
}
val robolectricSdkDir = layout.buildDirectory.dir("robolectric-sdk")
val copyRobolectricSdk by tasks.registering(Copy::class) {
    from(robolectricSdk)
    into(robolectricSdkDir)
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
            // Normal release builds never use the debug key: unsigned unless the release keystore is supplied, and
            // the published APK is signed on linux01 (apk-publish). The emulator update workflow asks for the
            // runner's own debug key so it can install and run the shrunk release build.
            signingConfig = if (emulatorTestSigning) signingConfigs.getByName("debug") else signingConfigs.findByName("release")
            isMinifyEnabled = true
            isShrinkResources = true
            proguardFiles(
                getDefaultProguardFile("proguard-android-optimize.txt"),
                "proguard-rules.pro",
            )
            if (providers.gradleProperty("bpEmulatorTestRules").orNull == "true") {
                // The debug instrumentation test APK runs in this process and reads the app's Kotlin stdlib.
                // Keep it whole for that test-only build; published release builds do not include this rule.
                proguardFiles("proguard-emulator-test.pro")
            }
        }
    }

    lint {
        abortOnError = true
    }

    testOptions {
        // Robolectric tests need the app's resources.
        unitTests.isIncludeAndroidResources = true
        unitTests.all {
            // Robolectric reads its SDK jar from robolectricSdkDir (filled by copyRobolectricSdk) and never
            // downloads at test time: robolectric.offline makes a missing jar fail the test.
            it.dependsOn(copyRobolectricSdk)
            it.systemProperty("robolectric.dependency.dir", robolectricSdkDir.get().asFile.absolutePath)
            it.systemProperty("robolectric.offline", "true")
            // The shared fixtures in <repo>/fixtures (app/android -> ../..).
            it.systemProperty("bubbleplay.fixtures", rootProject.file("../../fixtures").absolutePath)
            // The JVM tests read the shared contract fixtures in <repo>/app/test/fixtures/contract.
            it.systemProperty("bubbleplay.contract", rootProject.file("../test/fixtures/contract").absolutePath)
            // Relay e2e tests (src/test/.../e2e): BP_RELAY_SERVER_BIN names the bp-relay binary, and
            // BP_E2E_REQUIRED=1 (CI) turns a missing binary into a failure instead of a skip.
            it.inputs.property("bpRelayServerBin", System.getenv("BP_RELAY_SERVER_BIN") ?: "")
            it.inputs.property("bpE2eRequired", System.getenv("BP_E2E_REQUIRED") ?: "")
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

// With Android resources in the unit tests, AGP's package task reads the merged assets that Flutter's
// copyFlutterAssets* task writes, but does not declare the dependency (Gradle 9 rejects the build).
tasks.configureEach {
    if (name.startsWith("package") && name.endsWith("UnitTestForUnitTest")) {
        val variant = name.removePrefix("package").removeSuffix("UnitTestForUnitTest")
        dependsOn("copyFlutterAssets$variant")
    }
}

dependencies {
    implementation("com.squareup.okhttp3:okhttp:4.12.0")
    implementation("org.bouncycastle:bcprov-jdk18on:1.86")
    implementation("org.jetbrains.kotlinx:kotlinx-coroutines-android:1.10.2")
    testImplementation("junit:junit:4.13.2")
    testImplementation("org.json:json:20240303")
    // Released 2026-09-10; 4.17 is the newest 4.x and supports compileSdk 35.
    testImplementation("org.robolectric:robolectric:4.17")
    // The update run in an emulator (.github/workflows/android-update-emulator.yml); never part of the unit tests.
    androidTestImplementation("androidx.test:runner:1.6.2")
    androidTestImplementation("androidx.test.ext:junit:1.2.1")
}
