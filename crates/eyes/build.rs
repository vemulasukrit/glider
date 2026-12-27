//! Compiles the shaders while building, so the app starts without doing it.

use std::ffi::{CString, c_void};
use std::path::PathBuf;
use std::{env, fs, ptr};

const SOURCE: &str = "shaders/eyes.hlsl";
const PASSES: [(&str, &str); 5] =
    [("cover", "vs_5_0"), ("place", "ps_5_0"), ("shrink_x", "ps_5_0"), ("shrink_y", "ps_5_0"), ("compare", "ps_5_0")];

#[repr(C)]
struct Blob {
    table: *const BlobTable,
}

#[repr(C)]
struct BlobTable {
    query: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut Blob) -> u32,
    pointer: unsafe extern "system" fn(*mut Blob) -> *const u8,
    size: unsafe extern "system" fn(*mut Blob) -> usize,
}

#[link(name = "d3dcompiler")]
unsafe extern "system" {
    fn D3DCompile(
        source: *const c_void,
        length: usize,
        name: *const i8,
        defines: *const c_void,
        include: *const c_void,
        entry: *const i8,
        target: *const i8,
        flags: u32,
        effect_flags: u32,
        code: *mut *mut Blob,
        messages: *mut *mut Blob,
    ) -> i32;
}

/// Copies what the compiler handed out and gives it back.
fn take(blob: *mut Blob) -> Vec<u8> {
    if blob.is_null() {
        return Vec::new();
    }
    unsafe {
        let table = &*(*blob).table;
        let bytes = std::slice::from_raw_parts((table.pointer)(blob), (table.size)(blob)).to_vec();
        (table.release)(blob);
        bytes
    }
}

fn compile(source: &str, entry: &str, target: &str) -> Vec<u8> {
    const OPTIMISE_FULLY: u32 = 1 << 15;
    const WARNINGS_ARE_ERRORS: u32 = 1 << 18;
    let text = |s: &str| CString::new(s).expect("no zero bytes");
    let (name, entry_text, target_text) = (text(SOURCE), text(entry), text(target));
    let (mut code, mut messages) = (ptr::null_mut(), ptr::null_mut());
    let result = unsafe {
        D3DCompile(
            source.as_ptr().cast(),
            source.len(),
            name.as_ptr().cast(),
            ptr::null(),
            ptr::null(),
            entry_text.as_ptr().cast(),
            target_text.as_ptr().cast(),
            OPTIMISE_FULLY | WARNINGS_ARE_ERRORS,
            0,
            &mut code,
            &mut messages,
        )
    };
    let messages = String::from_utf8_lossy(&take(messages)).into_owned();
    assert!(result >= 0, "shader {entry} did not compile:\n{messages}");
    take(code)
}

fn main() {
    println!("cargo:rerun-if-changed={SOURCE}");
    println!("cargo:rerun-if-changed=build.rs");
    let source = fs::read_to_string(SOURCE).expect("the shader source");
    let out = PathBuf::from(env::var_os("OUT_DIR").expect("cargo sets this"));
    for (entry, target) in PASSES {
        fs::write(out.join(entry).with_extension("cso"), compile(&source, entry, target)).expect("a writable build folder");
    }
}
