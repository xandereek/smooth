//! Compiles the shaders of the glass. Doing it in the program would take a third of a second at every start, before the first picture.
use std::ffi::{c_char, c_void, CStr, CString};
use std::path::Path;
use std::ptr::{null, null_mut};
use std::{env, fs};

const SOURCE: &str = "src/liquid.hlsl";
/// D3DCOMPILE_OPTIMIZATION_LEVEL3
const BEST: u32 = 1 << 15;

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryA(name: *const c_char) -> *mut c_void;
    fn GetProcAddress(dll: *mut c_void, name: *const c_char) -> *const c_void;
}
type Text = *const c_char;
type D3DCompile = unsafe extern "system" fn(*const u8, usize, Text, *const c_void, *const c_void, Text, Text, u32, u32, *mut *mut Blob, *mut *mut Blob) -> i32;
#[repr(C)]
struct Blob {
    does: *const BlobDoes,
}
#[repr(C)]
struct BlobDoes {
    _unknown: [*const c_void; 3],
    at: unsafe extern "system" fn(*mut Blob) -> *const u8,
    len: unsafe extern "system" fn(*mut Blob) -> usize,
}
unsafe fn bytes<'a>(b: *mut Blob) -> &'a [u8] {
    if b.is_null() {
        return &[];
    }
    unsafe { std::slice::from_raw_parts(((*(*b).does).at)(b), ((*(*b).does).len)(b)) }
}

fn compile(with: D3DCompile, source: &str, entry: &str) -> Vec<u8> {
    let (name, target) = (CString::new(entry).unwrap(), CString::new(format!("{}_5_0", &entry[..2])).unwrap());
    let (mut code, mut wrong) = (null_mut(), null_mut());
    unsafe {
        let r = with(source.as_ptr(), source.len(), c"liquid.hlsl".as_ptr(), null(), null(), name.as_ptr(), target.as_ptr(), BEST, 0, &mut code, &mut wrong);
        assert!(r >= 0, "{entry}: {}", String::from_utf8_lossy(bytes(wrong)));
        bytes(code).to_vec()
    }
}

/// The functions that are a shader of their own: `vs_…` and `ps_…`.
fn entries(source: &str) -> impl Iterator<Item = &str> {
    let named = |l: &str| !l.starts_with([' ', '\t', '/']);
    source.lines().filter(move |l| named(l)).filter_map(|l| l.split_once('(')?.0.split_whitespace().last()).filter(|n| n.starts_with("vs_") || n.starts_with("ps_"))
}

fn main() {
    println!("cargo:rerun-if-changed={SOURCE}");
    println!("cargo:rerun-if-changed=build.rs");
    let out = env::var("OUT_DIR").expect("cargo says where to");
    let source = fs::read_to_string(SOURCE).expect("the shaders are there");
    let find = |dll: &CStr, name: &CStr| unsafe { GetProcAddress(LoadLibraryA(dll.as_ptr()), name.as_ptr()) };
    let found = find(c"d3dcompiler_47.dll", c"D3DCompile");
    assert!(!found.is_null(), "d3dcompiler_47.dll comes with Windows");
    let with = unsafe { std::mem::transmute::<*const c_void, D3DCompile>(found) };
    let mut list = String::new();
    for entry in entries(&source) {
        fs::write(Path::new(&out).join(entry), compile(with, &source, entry)).expect("a shader can be written");
        list += &format!("(\"{entry}\", include_bytes!(concat!(env!(\"OUT_DIR\"), \"/{entry}\"))),\n");
    }
    fs::write(Path::new(&out).join("shaders.rs"), format!("&[{list}]")).expect("the list of shaders can be written");
}
