// The engine's activity as a library: VeraActivity, the touch HUD, the helpers,
// the resources, and the Rust libraries cargo-ndk drops into src/main/jniLibs.
// `:app` is the stand-alone engine APK built on it; a launcher that wants to run
// matches embeds this module the same way and sets `veraGameProcess` (see the
// manifest) to run them in a process of their own.
plugins {
    id("com.android.library")
    id("org.jetbrains.kotlin.android")
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_17)
    }
}

dependencies {
    testImplementation("junit:junit:4.13.2")
    // The Java and Kotlin runtime notices ship in ../app/src/release/assets/NOTICE-Android.
    // The GameActivity base class the app's activity extends. The version must
    // match the GameActivity glue `android-activity` 0.6 compiles in
    // (GAMEACTIVITY_PACKED_VERSION 2.0.2); a mismatch fails at class load or at
    // the first native call, not at build time.
    implementation("androidx.games:games-activity:2.0.2")
    // GameActivity extends AppCompatActivity, so the activity needs an AppCompat
    // theme and this library on the classpath.
    implementation("androidx.appcompat:appcompat:1.7.0")
    // WOL sign-in uses the system credential provider (Android 14+ OS service;
    // AutofillOverlayView and Account.json cover older releases without pulling
    // closed-source Play Services AARs into the GPLv3 APK).
    implementation("androidx.credentials:credentials:1.5.0")
}

android {
    namespace = "org.vera20k"
    compileSdk = 36
    // Pinned to the installed version: AGP otherwise downloads the build-tools
    // release it prefers, which fails on a machine without network access to
    // dl.google.com in the middle of a build.
    buildToolsVersion = "36.1.0"
    // NDK r28 aligns LOAD segments for Android 15's 16 KB pages by default;
    // r27 and older need -Wl,-z,max-page-size=16384 instead (see P9).
    ndkVersion = "28.2.13676358"

    defaultConfig {
        // cpal 0.17's Android backend is AAudio, which needs API 26.
        minSdk = 26
        // Applied to every app that embeds this module and shrinks its release build (see the file).
        consumerProguardFiles("consumer-rules.pro")
    }

    compileOptions {
        sourceCompatibility = JavaVersion.VERSION_17
        targetCompatibility = JavaVersion.VERSION_17
    }

    // cargo-ndk writes libvera20k_android.so and libvera20k_mappic.so here; the
    // directory is generated and git-ignored. Every application that embeds this
    // library packages them.
    sourceSets.getByName("main").jniLibs.srcDir("src/main/jniLibs")
    // The packaged map and terrain live in the engine checkout's data/, two levels up:
    // relative to this module, not to the Gradle root, which an embedding
    // project makes its own.
    sourceSets.getByName("main").assets.srcDirs(file("../../data/Maps"), file("../../data/Terrain"))
}
