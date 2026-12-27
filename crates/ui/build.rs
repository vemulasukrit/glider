//! Compiles the shader while building, so the app starts without doing it.

use std::{env, ffi::c_void, ffi::CString, fs, path::PathBuf, ptr};

#[repr(C)]
struct Blob {
    vtable: *const BlobVtbl,
}
#[repr(C)]
struct BlobVtbl {
    query: usize,
    add_ref: usize,
    release: unsafe extern "system" fn(*mut Blob) -> u32,
    pointer: unsafe extern "system" fn(*mut Blob) -> *const u8,
    size: unsafe extern "system" fn(*mut Blob) -> usize,
}

#[link(name = "d3dcompiler")]
unsafe extern "system" {
    fn D3DCompile(
        src: *const c_void,
        len: usize,
        name: *const i8,
        defines: *const c_void,
        include: *const c_void,
        entry: *const i8,
        target: *const i8,
        flags1: u32,
        flags2: u32,
        code: *mut *mut Blob,
        errors: *mut *mut Blob,
    ) -> i32;
}

fn take(blob: *mut Blob) -> Vec<u8> {
    if blob.is_null() {
        return Vec::new();
    }
    unsafe {
        let v = &*(*blob).vtable;
        let bytes = std::slice::from_raw_parts((v.pointer)(blob), (v.size)(blob)).to_vec();
        (v.release)(blob);
        bytes
    }
}

fn main() {
    let path = "shaders/ui.hlsl";
    println!("cargo:rerun-if-changed={path}");
    println!("cargo:rerun-if-changed=build.rs");
    let src = fs::read_to_string(path).expect("shader source");
    let out = PathBuf::from(env::var("OUT_DIR").unwrap());
    let name = CString::new(path).unwrap();
    for (entry, target) in [("vs_main", "vs_5_0"), ("ps_main", "ps_5_0")] {
        let e = CString::new(entry).unwrap();
        let t = CString::new(target).unwrap();
        let (mut code, mut errors) = (ptr::null_mut(), ptr::null_mut());
        const OPTIMISE_FULLY: u32 = 1 << 15;
        let hr = unsafe {
            D3DCompile(
                src.as_ptr().cast(),
                src.len(),
                name.as_ptr().cast(),
                ptr::null(),
                ptr::null(),
                e.as_ptr().cast(),
                t.as_ptr().cast(),
                OPTIMISE_FULLY,
                0,
                &mut code,
                &mut errors,
            )
        };
        let messages = String::from_utf8_lossy(&take(errors)).into_owned();
        if hr < 0 {
            panic!("shader {entry} did not compile:\n{messages}");
        }
        fs::write(out.join(format!("{entry}.cso")), take(code)).unwrap();
    }
}
