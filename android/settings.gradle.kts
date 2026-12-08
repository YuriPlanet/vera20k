// Gradle root for the Android client. The Rust side, Cargo.toml and src/ next
// to this file, is built separately by cargo-ndk (see docs/en/android.md) and
// dropped into vera-activity/src/main/jniLibs; Gradle only packages it.
pluginManagement {
    repositories {
        google()
        System.getenv("VERA20K_CI_MAVEN_CENTRAL")?.let { maven(it) }
        mavenCentral()
        gradlePluginPortal()
    }
}

dependencyResolutionManagement {
    repositoriesMode.set(RepositoriesMode.FAIL_ON_PROJECT_REPOS)
    repositories {
        google()
        System.getenv("VERA20K_CI_MAVEN_CENTRAL")?.let { maven(it) }
        mavenCentral()
    }
}

rootProject.name = "vera20k"
include(":vera-activity")
include(":app")
