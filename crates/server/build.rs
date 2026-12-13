//! The migrations are embedded in the binary, so a change in them alone must rebuild it.

fn main() {
    println!("cargo::rerun-if-changed=migrations");
}
