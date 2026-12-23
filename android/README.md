# Android: the engine's side

The engine keeps only the Rust half of the Android port here:

| Crate | Library | What it is |
|---|---|---|
| `lib_main/` (`vera20k-android`) | `libvera20k_android.so` | `android_main`, the JNI methods of `org.vera20k.VeraActivity`, `VeraHeadless` and `MapPictureService`, and the hooks the engine reaches through statics |
| `lib_mappic/` (`vera20k-mappic`) | `libvera20k_mappic.so` | Compatibility target for older shells that load a separate library |

The activity and the separate `:mappic` service process both load `libvera20k_android.so`.
Package that library alone. The Gradle project, Kotlin runtime, resources, branding, packaging, signing and APK
release are in the [Android shell](https://github.com/YuriPlanet/vera20k-shell).
Apps that embed their own copy of the Kotlin runtime, such as the VERA20K
launcher's, can still build the compatibility target.

The JNI class, method and symbol names are a contract with every such app:
change them here first, then in each app. Building and the bridge are
described in [docs/en/android.md](../docs/en/android.md).
