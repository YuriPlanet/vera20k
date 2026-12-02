fn main() {
    // The hidden run's threads get bigger stacks through
    // `__wrap_pthread_create`, as the game's do: the loader's thread starts at
    // 2 MiB and the map load needs 8 MiB.
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("android") {
        println!("cargo:rustc-link-arg=-Wl,--wrap=pthread_create");
    }
}
