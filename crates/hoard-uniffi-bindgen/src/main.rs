//! UniFFI's binding generator. The Android build runs it on the built `hoard-core`
//! library to generate the Kotlin bindings (docs/design/android.md).

fn main() {
    uniffi::uniffi_bindgen_main()
}
