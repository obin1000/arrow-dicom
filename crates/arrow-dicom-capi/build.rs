//! Gives the shared library a name that does not depend on where it was built.
//! Without this, programs that link to it look for it in the build directory.

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    match std::env::var("CARGO_CFG_TARGET_OS").as_deref() {
        Ok("linux") => {
            println!("cargo::rustc-cdylib-link-arg=-Wl,-soname,libarrow_dicom_c.so");
        }
        Ok("macos") => {
            println!(
                "cargo::rustc-cdylib-link-arg=-Wl,-install_name,@rpath/libarrow_dicom_c.dylib"
            );
        }
        _ => {}
    }
}
