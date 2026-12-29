use std::env;
use std::fs;
use std::path::PathBuf;

const RT_ICON: u16 = 3;
const RT_GROUP_ICON: u16 = 14;
const RES_MEMORY_FLAGS: u16 = 0x1030;
const LANG_EN_US: u16 = 0x0409;

fn push_res(out: &mut Vec<u8>, res_type: u16, res_id: u16, memory_flags: u16, lang_id: u16, data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_le_bytes());
    out.extend_from_slice(&32u32.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&res_type.to_le_bytes());
    out.extend_from_slice(&0xFFFFu16.to_le_bytes());
    out.extend_from_slice(&res_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&memory_flags.to_le_bytes());
    out.extend_from_slice(&lang_id.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(&0u32.to_le_bytes());
    out.extend_from_slice(data);
    while out.len() % 4 != 0 {
        out.push(0);
    }
}

fn read_u16(bytes: &[u8], offset: usize) -> u16 {
    u16::from_le_bytes([bytes[offset], bytes[offset + 1]])
}

fn read_u32(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes([
        bytes[offset],
        bytes[offset + 1],
        bytes[offset + 2],
        bytes[offset + 3],
    ])
}

fn main() {
    println!("cargo:rerun-if-changed=assets/favicon.ico");
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let ico = fs::read("assets/favicon.ico").expect("failed to read assets/favicon.ico");
    assert!(ico.len() >= 6, "assets/favicon.ico is too short");
    assert_eq!(read_u16(&ico, 2), 1, "assets/favicon.ico is not an ICO file");
    let count = read_u16(&ico, 4) as usize;
    assert!(count > 0 && ico.len() >= 6 + count * 16, "invalid ICO directory");

    let mut res = Vec::with_capacity(ico.len() + 256);
    push_res(&mut res, 0, 0, 0, 0, &[]);

    let mut grp = Vec::with_capacity(6 + count * 14);
    grp.extend_from_slice(&0u16.to_le_bytes());
    grp.extend_from_slice(&1u16.to_le_bytes());
    grp.extend_from_slice(&(count as u16).to_le_bytes());

    for i in 0..count {
        let e = 6 + i * 16;
        let size = read_u32(&ico, e + 8) as usize;
        let off = read_u32(&ico, e + 12) as usize;
        let end = off.checked_add(size).expect("ICO entry offset overflow");
        assert!(end <= ico.len(), "ICO entry out of bounds");

        let icon_id = (i + 1) as u16;
        push_res(&mut res, RT_ICON, icon_id, RES_MEMORY_FLAGS, LANG_EN_US, &ico[off..end]);
        grp.extend_from_slice(&ico[e..e + 12]);
        grp.extend_from_slice(&icon_id.to_le_bytes());
    }

    push_res(&mut res, RT_GROUP_ICON, 1, RES_MEMORY_FLAGS, LANG_EN_US, &grp);

    let out_dir = PathBuf::from(env::var("OUT_DIR").expect("OUT_DIR not set"));
    let res_path = out_dir.join("zvera-icon.res");
    fs::write(&res_path, res).expect("failed to write zvera-icon.res");
    println!("cargo:rustc-link-arg-bins={}", res_path.display());
}
