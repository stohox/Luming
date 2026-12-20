use std::env;
use std::fs;
use std::path::PathBuf;

const UAC_MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0" xmlns:asmv3="urn:schemas-microsoft-com:asm.v3">
  <assemblyIdentity version="1.2.2.0" processorArchitecture="amd64" name="stohox.Luming.Setup" type="win32"/>
  <description>鹿鸣 Luming 输入法安装程序</description>
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security>
      <requestedPrivileges>
        <requestedExecutionLevel level="requireAdministrator" uiAccess="false"/>
      </requestedPrivileges>
    </security>
  </trustInfo>
  <asmv3:application>
    <asmv3:windowsSettings>
      <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
      <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2</dpiAwareness>
    </asmv3:windowsSettings>
  </asmv3:application>
</assembly>
"#;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let root = manifest_dir.join("../..");
    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());

    // 1. Compress embedded dist files into OUT_DIR/payload.bin.
    // luming_tsf32.dll is optional: it is only produced when a 32-bit mingw toolchain is available.
    let files = [
        ("Luming.exe", root.join("dist/Luming.exe")),
        ("luming_tsf.dll", root.join("dist/luming_tsf.dll")),
        ("base.dict", root.join("dist/base.dict")),
        ("luming_tsf32.dll", root.join("dist/luming_tsf32.dll")),
    ];

    let mut bundle = Vec::new();
    let mut embedded_count = 0u32;
    let mut entries: Vec<(&str, Vec<u8>)> = Vec::new();
    for (name, path) in &files {
        println!("cargo:rerun-if-changed={}", path.display());
        if let Ok(raw) = fs::read(path) {
            let compressed = miniz_oxide::deflate::compress_to_vec(&raw, 6);
            entries.push((name, compressed));
            embedded_count += 1;
        }
    }

    bundle.extend_from_slice(b"LMG1");
    bundle.extend_from_slice(&embedded_count.to_le_bytes());
    for (name, comp) in &entries {
        let nb = name.as_bytes();
        bundle.extend_from_slice(&(nb.len() as u16).to_le_bytes());
        bundle.extend_from_slice(nb);
        bundle.extend_from_slice(&(comp.len() as u32).to_le_bytes());
        bundle.extend_from_slice(comp);
    }
    fs::write(out_dir.join("payload.bin"), &bundle).expect("failed to write payload.bin");

    // 2. Embed multi-size luming.ico + UAC manifest directly into COFF .rsrc
    // Use `requireAdministrator` for release builds; `asInvoker` for debug/test so `cargo test` runs non-elevated.
    let profile = env::var("PROFILE").unwrap_or_default();
    let manifest_xml = if profile == "release" {
        UAC_MANIFEST.to_string()
    } else {
        UAC_MANIFEST.replace("requireAdministrator", "asInvoker")
    };
    let ico_path = root.join("assets/luming.ico");
    println!("cargo:rerun-if-changed={}", ico_path.display());
    let ico = fs::read(&ico_path).expect("failed to read assets/luming.ico");
    let obj_bytes = build_icon_and_manifest_coff(&ico, manifest_xml.as_bytes())
        .expect("failed to build COFF resource object");
    let obj_path = out_dir.join("luming_setup_rsrc.o");
    fs::write(&obj_path, obj_bytes).expect("failed to write luming_setup_rsrc.o");
    println!("cargo:rustc-link-arg={}", obj_path.display());
}

fn read_u16(b: &[u8], off: usize) -> u16 {
    u16::from_le_bytes([b[off], b[off + 1]])
}

fn read_u32(b: &[u8], off: usize) -> u32 {
    u32::from_le_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

fn push_u16(out: &mut Vec<u8>, v: u16) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_u32(out: &mut Vec<u8>, v: u32) {
    out.extend_from_slice(&v.to_le_bytes());
}

fn push_dir(out: &mut Vec<u8>, entries: &[(u32, u32)]) {
    push_u32(out, 0);
    push_u32(out, 0);
    push_u16(out, 0);
    push_u16(out, 0);
    push_u16(out, 0);
    push_u16(out, entries.len() as u16);
    for &(id, offset_to_data) in entries {
        push_u32(out, id);
        push_u32(out, offset_to_data);
    }
}

fn align4(v: usize) -> usize {
    (v + 3) & !3
}

/// Build an x86_64 COFF `.rsrc` object embedding:
/// - `RT_ICON` (3), IDs 1..=N
/// - `RT_GROUP_ICON` (14), ID 1
/// - `RT_MANIFEST` (24), ID 1
fn build_icon_and_manifest_coff(ico: &[u8], manifest: &[u8]) -> Result<Vec<u8>, &'static str> {
    if ico.len() < 6 {
        return Err("ico too short");
    }
    let id_type = read_u16(ico, 2);
    let count = read_u16(ico, 4) as usize;
    if id_type != 1 || count == 0 || ico.len() < 6 + count * 16 {
        return Err("invalid ico header");
    }

    let mut images: Vec<&[u8]> = Vec::with_capacity(count);
    let mut group_payload: Vec<u8> = Vec::with_capacity(6 + count * 14);
    push_u16(&mut group_payload, 0);
    push_u16(&mut group_payload, 1);
    push_u16(&mut group_payload, count as u16);

    for i in 0..count {
        let e = 6 + i * 16;
        let size = read_u32(ico, e + 8) as usize;
        let offset = read_u32(ico, e + 12) as usize;
        if offset + size > ico.len() {
            return Err("ico entry out of bounds");
        }
        images.push(&ico[offset..offset + size]);
        group_payload.extend_from_slice(&ico[e..e + 12]);
        push_u16(&mut group_payload, (i + 1) as u16);
    }

    let off_root = 0usize;
    let sz_root = 16 + 3 * 8; // RT_ICON(3), RT_GROUP_ICON(14), RT_MANIFEST(24)

    let off_type_icon = off_root + sz_root;
    let sz_type_icon = 16 + count * 8;

    let off_type_group = off_type_icon + sz_type_icon;
    let sz_type_group = 16 + 8;

    let off_type_manifest = off_type_group + sz_type_group;
    let sz_type_manifest = 16 + 8;

    let sz_lang_dir = 16 + 8;
    let off_lang_icon_base = off_type_manifest + sz_type_manifest;
    let off_lang_group = off_lang_icon_base + count * sz_lang_dir;
    let off_lang_manifest = off_lang_group + sz_lang_dir;

    let sz_data_entry = 16;
    let off_de_icon_base = off_lang_manifest + sz_lang_dir;
    let off_de_group = off_de_icon_base + count * sz_data_entry;
    let off_de_manifest = off_de_group + sz_data_entry;

    let mut cur = align4(off_de_manifest + sz_data_entry);
    let mut off_payload_icons = Vec::with_capacity(count);
    for img in &images {
        off_payload_icons.push(cur);
        cur = align4(cur + img.len());
    }
    let off_payload_group = cur;
    cur = align4(cur + group_payload.len());
    let off_payload_manifest = cur;
    let rsrc_total_size = align4(off_payload_manifest + manifest.len());

    let mut rsrc = Vec::with_capacity(rsrc_total_size);
    const DIR_FLAG: u32 = 0x8000_0000;

    // 1. Root directory (IDs strictly ascending: 3, 14, 24)
    push_dir(
        &mut rsrc,
        &[
            (3, DIR_FLAG | off_type_icon as u32),
            (14, DIR_FLAG | off_type_group as u32),
            (24, DIR_FLAG | off_type_manifest as u32),
        ],
    );

    // 2. Type subdirectories
    let icon_entries: Vec<(u32, u32)> = (0..count)
        .map(|i| ((i + 1) as u32, DIR_FLAG | (off_lang_icon_base + i * sz_lang_dir) as u32))
        .collect();
    push_dir(&mut rsrc, &icon_entries);
    push_dir(&mut rsrc, &[(1, DIR_FLAG | off_lang_group as u32)]);
    push_dir(&mut rsrc, &[(1, DIR_FLAG | off_lang_manifest as u32)]);

    // 3. Language subdirectories (0x0409)
    for i in 0..count {
        push_dir(&mut rsrc, &[(0x0409, (off_de_icon_base + i * sz_data_entry) as u32)]);
    }
    push_dir(&mut rsrc, &[(0x0409, off_de_group as u32)]);
    push_dir(&mut rsrc, &[(0x0409, off_de_manifest as u32)]);

    // 4. Data entries + relocations
    let mut relocs: Vec<u32> = Vec::with_capacity(count + 2);
    for (i, img) in images.iter().enumerate() {
        relocs.push(rsrc.len() as u32);
        push_u32(&mut rsrc, off_payload_icons[i] as u32);
        push_u32(&mut rsrc, img.len() as u32);
        push_u32(&mut rsrc, 0);
        push_u32(&mut rsrc, 0);
    }
    {
        relocs.push(rsrc.len() as u32);
        push_u32(&mut rsrc, off_payload_group as u32);
        push_u32(&mut rsrc, group_payload.len() as u32);
        push_u32(&mut rsrc, 0);
        push_u32(&mut rsrc, 0);
    }
    {
        relocs.push(rsrc.len() as u32);
        push_u32(&mut rsrc, off_payload_manifest as u32);
        push_u32(&mut rsrc, manifest.len() as u32);
        push_u32(&mut rsrc, 0);
        push_u32(&mut rsrc, 0);
    }

    // 5. Raw payloads
    for (i, img) in images.iter().enumerate() {
        rsrc.resize(off_payload_icons[i], 0);
        rsrc.extend_from_slice(img);
    }
    rsrc.resize(off_payload_group, 0);
    rsrc.extend_from_slice(&group_payload);
    rsrc.resize(off_payload_manifest, 0);
    rsrc.extend_from_slice(manifest);
    rsrc.resize(rsrc_total_size, 0);

    // Wrap into x86_64 COFF object
    let ptr_raw_data = 20 + 40;
    let ptr_relocs = ptr_raw_data + rsrc.len();
    let ptr_symtab = ptr_relocs + relocs.len() * 10;

    let mut obj = Vec::with_capacity(ptr_symtab + 18 + 4);
    push_u16(&mut obj, 0x8664);
    push_u16(&mut obj, 1);
    push_u32(&mut obj, 0);
    push_u32(&mut obj, ptr_symtab as u32);
    push_u32(&mut obj, 1);
    push_u16(&mut obj, 0);
    push_u16(&mut obj, 0);

    obj.extend_from_slice(b".rsrc\0\0\0");
    push_u32(&mut obj, 0);
    push_u32(&mut obj, 0);
    push_u32(&mut obj, rsrc.len() as u32);
    push_u32(&mut obj, ptr_raw_data as u32);
    push_u32(&mut obj, ptr_relocs as u32);
    push_u32(&mut obj, 0);
    push_u16(&mut obj, relocs.len() as u16);
    push_u16(&mut obj, 0);
    push_u32(&mut obj, 0x4000_0040);

    obj.extend_from_slice(&rsrc);

    for va in relocs {
        push_u32(&mut obj, va);
        push_u32(&mut obj, 0);
        push_u16(&mut obj, 0x0003); // IMAGE_REL_AMD64_ADDR32NB
    }

    obj.extend_from_slice(b".rsrc\0\0\0");
    push_u32(&mut obj, 0);
    push_u16(&mut obj, 1);
    push_u16(&mut obj, 0);
    obj.push(3); // IMAGE_SYM_CLASS_STATIC
    obj.push(0);

    push_u32(&mut obj, 4);
    Ok(obj)
}
