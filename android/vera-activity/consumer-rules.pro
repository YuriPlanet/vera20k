# The engine's Rust side reaches this package through JNI: it calls Kotlin methods by name and Kotlin
# calls the library's `native` methods by symbol, neither of which R8 can see. An app that shrinks its
# release build (the launcher shell does) must keep all of it.
-keep class org.vera20k.** { *; }
-keepclasseswithmembernames class * {
    native <methods>;
}
