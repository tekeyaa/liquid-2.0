use std::{env, fs, io, path::PathBuf};

include!("icon_data.rs");

fn word(out: &mut Vec<u8>, value: u16) {
    out.extend(value.to_le_bytes());
}

fn dword(out: &mut Vec<u8>, value: u32) {
    out.extend(value.to_le_bytes());
}

fn resource(out: &mut Vec<u8>, kind: u16, id: u16, data: &[u8]) {
    dword(out, data.len() as u32);
    dword(out, 32);
    word(out, 0xffff);
    word(out, kind);
    word(out, 0xffff);
    word(out, id);
    dword(out, 0);
    word(out, if kind == 0 { 0 } else { 0x1030 });
    word(out, 0);
    dword(out, 0);
    dword(out, 0);
    out.extend(data);
    while !out.len().is_multiple_of(4) {
        out.push(0);
    }
}

fn main() -> io::Result<()> {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=icon_data.rs");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }
    let mut res = Vec::new();
    resource(&mut res, 0, 0, &[]);
    let mut group = Vec::new();
    word(&mut group, 0);
    word(&mut group, 1);
    word(&mut group, ICONS.len() as u16);
    for (index, &(size, data)) in ICONS.iter().enumerate() {
        let id = (index + 1) as u16;
        resource(&mut res, 3, id, data);
        group.extend([if size == 256 { 0 } else { size as u8 }; 2]);
        group.extend([0, 0]);
        word(&mut group, 1);
        word(&mut group, 32);
        dword(&mut group, data.len() as u32);
        word(&mut group, id);
    }
    resource(&mut res, 14, 1, &group);
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or_else(|| io::Error::other("OUT_DIR missing"))?);
    let path = out.join("luminary.res");
    fs::write(&path, res)?;
    println!("cargo:rustc-link-arg-bin=Luminary-Zapret={}", path.display());
    Ok(())
}
