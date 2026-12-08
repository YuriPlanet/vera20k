// The stand-alone engine APK: a thin application over :vera-activity, which
// holds the activity, the resources and the native libraries. This module owns
// what only an installable app has: the application id and version, the
// launcher-icon aliases, signing and the ABI list.
plugins {
    id("com.android.application")
}

dependencies {
    // The Java and Kotlin runtime notices ship in src/release/assets/NOTICE-Android.
    implementation(project(":vera-activity"))
}

// versionName reads the Cargo package version, so the APK and the binary inside
// it cannot drift apart (they did once: a 0.2.7 bump changed Cargo.toml while
// this file still said 0.2.6). The official release workflow supplies a versionCode
// derived from its UTC build time so successive builds of one version can update.
val veraVersionName: String = rootProject.file("../Cargo.toml")
    .readLines()
    .first { it.trimStart().startsWith("version = ") }
    .substringAfter('"')
    .substringBefore('"')
val veraVersionCode = providers.gradleProperty("veraVersionCode").orElse("207").get().toInt()
require(veraVersionCode in 1..2_100_000_000) { "veraVersionCode must be between 1 and 2100000000" }

android {
    // Not org.vera20k: the library owns that namespace (and its R class).
    namespace = "org.vera20k.app"
    compileSdk = 36
    // Pinned to the installed version: AGP otherwise downloads the build-tools
    // release it prefers, which fails on a machine without network access to
    // dl.google.com in the middle of a build.
    buildToolsVersion = "36.1.0"
    ndkVersion = "28.2.13676358"

    defaultConfig {
        applicationId = "org.vera20k"
        minSdk = 26
        targetSdk = 36
        versionCode = veraVersionCode
        versionName = veraVersionName

        // arm64 is the Play requirement and the only ABI worth a real device
        // build; x86_64 exists for the emulator. armeabi-v7a is deliberately
        // absent — 32-bit address space cannot hold a 20k-unit game.
        ndk {
            abiFilters += listOf("arm64-v8a", "x86_64")
        }

        // The stand-alone APK is one process: the game activity runs in the
        // application's own process (its name is the application id). A launcher
        // that embeds :vera-activity sets ":game" here instead.
        manifestPlaceholders["veraGameProcess"] = "org.vera20k"
    }

    // The debug keystore AGP generates lives in the checkout, not in
    // %USERPROFILE%\.android. That folder is not writable in a sandboxed shell
    // or most CI containers, and validateSigningDebug then fails on
    // `debug.keystore.lock` after every other task has already succeeded.
    signingConfigs {
        getByName("debug") {
            storeFile = rootProject.file(".android/debug.keystore")
        }
    }

    buildTypes {
        debug {
            isMinifyEnabled = false
        }
        release {
            // Keep JVM entry points named for the native JNI callbacks.
            // The shipping Cargo command strips native symbols separately.
            isMinifyEnabled = false
        }
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    packaging {
        // Keep the .so uncompressed and mapped from the APK
        // (extractNativeLibs="false" in the manifest).
        jniLibs.useLegacyPackaging = false
    }
}
