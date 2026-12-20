use std::env;
use std::fs;
use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico_path = manifest_dir.join("../../assets/luming.ico");
    println!("cargo:rerun-if-changed={}", ico_path.display());

    let ico = fs::read(&ico_path).expect("failed to read assets/luming.ico");
    // A COFF .rsrc object must match the target architecture: the same DLL is
    // built as x86_64 for 64-bit hosts and as i686 for 32-bit (WOW64) hosts.
    let is_x86 = env::var("CARGO_CFG_TARGET_ARCH").as_deref() == Ok("x86");
    let obj_bytes = build_icon_coff_rsrc(&ico, is_x86).expect("invalid luming.ico");

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let obj_path = out_dir.join("luming_icon_rsrc.o");
    fs::write(&obj_path, obj_bytes).expect("failed to write luming_icon_rsrc.o");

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
    // IMAGE_RESOURCE_DIRECTORY (16 bytes)
    push_u32(out, 0); // Characteristics
    push_u32(out, 0); // TimeDateStamp
    push_u16(out, 0); // MajorVersion
    push_u16(out, 0); // MinorVersion
    push_u16(out, 0); // NumberOfNamedEntries
    push_u16(out, entries.len() as u16); // NumberOfIdEntries
    for &(id, offset_to_data) in entries {
        push_u32(out, id);
        push_u32(out, offset_to_data);
    }
}

fn align4(v: usize) -> usize {
    (v + 3) & !3
}

/// Compile a multi-size `.ico` directly into a COFF `.rsrc` object file
/// with `RT_ICON` (3) and `RT_GROUP_ICON` (14, ID=1). Zero external tools required.
fn build_icon_coff_rsrc(ico: &[u8], is_x86: bool) -> Result<Vec<u8>, &'static str> {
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
        // GRPICONDIRENTRY: first 12 bytes of ICONDIRENTRY + u16 nID
        group_payload.extend_from_slice(&ico[e..e + 12]);
        push_u16(&mut group_payload, (i + 1) as u16);
    }

    // Compute layout offsets within `.rsrc`
    let off_root = 0usize;
    let sz_root = 16 + 2 * 8;

    let off_type_icon = off_root + sz_root;
    let sz_type_icon = 16 + count * 8;

    let off_type_group = off_type_icon + sz_type_icon;
    let sz_type_group = 16 + 8;

    let off_lang_icon_base = off_type_group + sz_type_group;
    let sz_lang_dir = 16 + 8;
    let off_lang_group = off_lang_icon_base + count * sz_lang_dir;

    let off_data_entry_icon_base = off_lang_group + sz_lang_dir;
    let sz_data_entry = 16;
    let off_data_entry_group = off_data_entry_icon_base + count * sz_data_entry;

    let mut cur_payload = align4(off_data_entry_group + sz_data_entry);
    let mut off_payload_icons = Vec::with_capacity(count);
    for img in &images {
        off_payload_icons.push(cur_payload);
        cur_payload = align4(cur_payload + img.len());
    }
    let off_payload_group = cur_payload;
    let rsrc_total_size = align4(off_payload_group + group_payload.len());

    // Assemble `.rsrc` bytes
    let mut rsrc = Vec::with_capacity(rsrc_total_size);
    const DIR_FLAG: u32 = 0x8000_0000;

    // 1. Root directory (ID 3 = RT_ICON, ID 14 = RT_GROUP_ICON)
    push_dir(
        &mut rsrc,
        &[
            (3, DIR_FLAG | off_type_icon as u32),
            (14, DIR_FLAG | off_type_group as u32),
        ],
    );

    // 2. RT_ICON name/id directory
    let icon_type_entries: Vec<(u32, u32)> = (0..count)
        .map(|i| ((i + 1) as u32, DIR_FLAG | (off_lang_icon_base + i * sz_lang_dir) as u32))
        .collect();
    push_dir(&mut rsrc, &icon_type_entries);

    // 3. RT_GROUP_ICON name/id directory (ID 1)
    push_dir(&mut rsrc, &[(1, DIR_FLAG | off_lang_group as u32)]);

    // 4. Language directories (0x0409 en-US)
    for i in 0..count {
        push_dir(&mut rsrc, &[(0x0409, (off_data_entry_icon_base + i * sz_data_entry) as u32)]);
    }
    push_dir(&mut rsrc, &[(0x0409, off_data_entry_group as u32)]);

    // 5. IMAGE_RESOURCE_DATA_ENTRY records + relocations
    let mut relocs: Vec<u32> = Vec::with_capacity(count + 1);
    for (i, img) in images.iter().enumerate() {
        let entry_off = rsrc.len() as u32;
        relocs.push(entry_off);
        push_u32(&mut rsrc, off_payload_icons[i] as u32);
        push_u32(&mut rsrc, img.len() as u32);
        push_u32(&mut rsrc, 0);
        push_u32(&mut rsrc, 0);
    }
    {
        let entry_off = rsrc.len() as u32;
        relocs.push(entry_off);
        push_u32(&mut rsrc, off_payload_group as u32);
        push_u32(&mut rsrc, group_payload.len() as u32);
        push_u32(&mut rsrc, 0);
        push_u32(&mut rsrc, 0);
    }

    // 6. Payloads
    for (i, img) in images.iter().enumerate() {
        rsrc.resize(off_payload_icons[i], 0);
        rsrc.extend_from_slice(img);
    }
    rsrc.resize(off_payload_group, 0);
    rsrc.extend_from_slice(&group_payload);
    rsrc.resize(rsrc_total_size, 0);

    // Wrap into a COFF object matching the target machine type.
    let ptr_raw_data = 20 + 40;
    let ptr_relocs = ptr_raw_data + rsrc.len();
    let ptr_symtab = ptr_relocs + relocs.len() * 10;

    let mut obj = Vec::with_capacity(ptr_symtab + 18 + 4);
    // COFF File Header (20 bytes)
    push_u16(&mut obj, if is_x86 { 0x014C } else { 0x8664 }); // I386 / AMD64
    push_u16(&mut obj, 1); // NumberOfSections
    push_u32(&mut obj, 0); // TimeDateStamp
    push_u32(&mut obj, ptr_symtab as u32); // PointerToSymbolTable
    push_u32(&mut obj, 1); // NumberOfSymbols
    push_u16(&mut obj, 0); // SizeOfOptionalHeader
    push_u16(&mut obj, 0); // Characteristics

    // Section Header ".rsrc" (40 bytes)
    obj.extend_from_slice(b".rsrc\0\0\0");
    push_u32(&mut obj, 0); // VirtualSize
    push_u32(&mut obj, 0); // VirtualAddress
    push_u32(&mut obj, rsrc.len() as u32); // SizeOfRawData
    push_u32(&mut obj, ptr_raw_data as u32); // PointerToRawData
    push_u32(&mut obj, ptr_relocs as u32); // PointerToRelocations
    push_u32(&mut obj, 0); // PointerToLinenumbers
    push_u16(&mut obj, relocs.len() as u16); // NumberOfRelocations
    push_u16(&mut obj, 0); // NumberOfLinenumbers
    push_u32(&mut obj, 0x4000_0040); // IMAGE_SCN_CNT_INITIALIZED_DATA | IMAGE_SCN_MEM_READ

    // Section Raw Data
    obj.extend_from_slice(&rsrc);

    // Relocations (10 bytes each): IMAGE_REL_I386_DIR32NB = 0x0007,
    // IMAGE_REL_AMD64_ADDR32NB = 0x0003.
    let reloc_type: u16 = if is_x86 { 0x0007 } else { 0x0003 };
    for va in relocs {
        push_u32(&mut obj, va);
        push_u32(&mut obj, 0); // Symbol index 0 (".rsrc")
        push_u16(&mut obj, reloc_type);
    }

    // Symbol Table: 1 section symbol ".rsrc" (18 bytes)
    obj.extend_from_slice(b".rsrc\0\0\0");
    push_u32(&mut obj, 0); // Value
    push_u16(&mut obj, 1); // SectionNumber (1-based)
    push_u16(&mut obj, 0); // Type
    obj.push(3); // StorageClass = IMAGE_SYM_CLASS_STATIC
    obj.push(0); // NumberOfAuxSymbols

    // Empty String Table (4 bytes size header)
    push_u32(&mut obj, 4);

    Ok(obj)
}
