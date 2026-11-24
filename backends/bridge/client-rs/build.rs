use std::path::PathBuf;

fn main() {
    println!("cargo:rerun-if-changed=../../../frontends/qti/aidl/aidl");

    let result = rsbinder_aidl::Builder::new()
        .source(PathBuf::from("../../../frontends/qti/aidl/aidl"))
        .include_dir(PathBuf::from("../../../frontends/qti/aidl/aidl"))
        .output("uimremote.rs")
        .generate();

    if let Err(err) = result {
        eprintln!("{:?}", miette::Report::new(err));
        std::process::exit(1);
    }
}
