# Verify PE32/PE32+ bitness, COM exports and native-only Windows DLL dependencies of dist artifacts
$ErrorActionPreference = "Stop"
$Root = Split-Path -Parent $PSScriptRoot
Push-Location $Root
try {
    python -c "
import struct, sys
FORBIDDEN = ('libgcc', 'libstdc++', 'libwinpthread', 'mingw', 'vcruntime')
REQUIRED_EXPORTS = {'DllCanUnloadNow', 'DllGetClassObject', 'DllRegisterServer', 'DllUnregisterServer'}

def inspect_pe(path, expect_magic, check_exports=False):
    data = open(path, 'rb').read()
    pe_off = struct.unpack_from('<I', data, 0x3C)[0]
    assert data[pe_off:pe_off+4] == b'PE\0\0', f'{path}: invalid PE signature'
    num_sec = struct.unpack_from('<H', data, pe_off+6)[0]
    opt_sz = struct.unpack_from('<H', data, pe_off+20)[0]
    opt_off = pe_off + 24
    magic = struct.unpack_from('<H', data, opt_off)[0]
    assert magic == expect_magic, f'{path}: unexpected PE magic {hex(magic)} (expected {hex(expect_magic)})'
    # Data directory starts at +112 in PE32+ optional header, +96 in PE32.
    dd_off = opt_off + (112 if magic == 0x20B else 96)
    exp_rva, _ = struct.unpack_from('<II', data, dd_off)
    imp_rva, _ = struct.unpack_from('<II', data, dd_off + 8)
    secs = []
    sec_off = opt_off + opt_sz
    for i in range(num_sec):
        vsz, vrva, rsz, rptr = struct.unpack_from('<IIII', data, sec_off + i*40 + 8)
        secs.append((vrva, max(vsz, rsz), rptr))
    def rva2off(rva):
        for vrva, sz, rptr in secs:
            if vrva <= rva < vrva + sz:
                return rptr + (rva - vrva)
        return None
    def cstr(off):
        return data[off:data.index(b'\0', off)].decode('ascii', 'replace')
    imports = []
    if imp_rva:
        off = rva2off(imp_rva)
        while True:
            _, _, _, name_rva, _ = struct.unpack_from('<IIIII', data, off)
            if name_rva == 0: break
            imports.append(cstr(rva2off(name_rva)))
            off += 20
    label = 'PE32+ x64' if magic == 0x20B else 'PE32 x86'
    print(f'=== {path} ({label}) ===')
    print('  Imports:', ', '.join(imports))
    for dll in imports:
        if any(bad in dll.lower() for bad in FORBIDDEN):
            raise SystemExit(f'ERROR: forbidden runtime DLL dependency: {dll}')
    if check_exports:
        exports = set()
        if exp_rva:
            off = rva2off(exp_rva)
            num_names = struct.unpack_from('<I', data, off + 24)[0]
            names_rva = struct.unpack_from('<I', data, off + 32)[0]
            noff = rva2off(names_rva)
            for i in range(num_names):
                nrva = struct.unpack_from('<I', data, noff + i*4)[0]
                exports.add(cstr(rva2off(nrva)))
        print('  Exports:', ', '.join(sorted(exports)))
        missing = REQUIRED_EXPORTS - exports
        if missing:
            raise SystemExit(f'ERROR: missing COM exports: {missing}')

import glob, os
PE32P, PE32 = 0x20B, 0x10B
inspect_pe('dist/luming_tsf.dll', PE32P, check_exports=True)
if os.path.exists('dist/luming_tsf32.dll'):
    inspect_pe('dist/luming_tsf32.dll', PE32, check_exports=True)
else:
    raise SystemExit('ERROR: missing dist/luming_tsf32.dll (32-bit apps would be unsupported)')
inspect_pe('dist/Luming.exe', PE32P, check_exports=False)
for setup in sorted(glob.glob('dist/Luming-Setup-v*-x64.exe')):
    inspect_pe(setup, PE32P, check_exports=False)
print('PE verification PASSED.')
"
    if ($LASTEXITCODE -ne 0) { throw "PE verification failed" }
} finally {
    Pop-Location
}
