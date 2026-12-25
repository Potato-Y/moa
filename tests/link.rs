use std::ffi::{CStr, c_char};
unsafe extern "C" {
    fn ghostty_type_json() -> *const c_char;
}
#[test]
fn library_loads() {
    let json = unsafe { CStr::from_ptr(ghostty_type_json()) }
        .to_str()
        .unwrap();

    assert!(
        json.contains("GhosttyGridRef"),
        "{}",
        &json[..200.min(json.len())]
    );
}
