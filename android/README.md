# Android: the engine's side

The engine keeps only the Rust half of the Android port here:

| Crate | Library | What it is |
|---|---|---|
| `lib_main/` (`vera20k-android`) | `libvera20k_android.so` | `android_main`, the JNI methods of `org.vera20k.VeraActivity` and `VeraHeadless`, and the hooks the engine reaches through statics |
| `lib_mappic/` (`vera20k-mappic`) | `libvera20k_mappic.so` | The map-picture helper, `org.vera20k.MapPictureService.nativeRun` |

Everything an app adds around them (the Gradle project, the Kotlin runtime the
libraries call back into, resources, branding, packaging, signing and the APK
release) is in the [Android shell](https://github.com/YuriPlanet/vera20k-shell).
Apps that embed their own copy of the Kotlin runtime, such as the VERA20K
launcher's, build these two libraries from an engine checkout the same way.

The JNI class, method and symbol names are a contract with every such app:
change them here first, then in each app. Building and the bridge are
described in [docs/en/android.md](../docs/en/android.md).
