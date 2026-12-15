"""Does Apple's Windows software (iTunes) encode AAC-ELD, the one sound format Sill's app plays?"""
import ctypes as C, glob, math, os, struct, sys

class ASBD(C.Structure):
    _fields_ = [("rate", C.c_double)] + [(n, C.c_uint32) for n in ("id", "flags", "bpp", "fpp", "bpf", "ch", "bits", "res")]
class Buf(C.Structure):
    _fields_ = [("ch", C.c_uint32), ("size", C.c_uint32), ("data", C.c_void_p)]
class BufList(C.Structure):
    _fields_ = [("n", C.c_uint32), ("b", Buf)]
class Desc(C.Structure):
    _fields_ = [("off", C.c_int64), ("varf", C.c_uint32), ("size", C.c_uint32)]
cc = lambda s: struct.unpack(">I", s.encode())[0]

roots = [r"C:\Program Files\iTunes", r"C:\Program Files\Common Files\Apple", r"C:\Program Files (x86)\Common Files\Apple", r"C:\Program Files\WindowsApps"]
found = [p for r in roots for p in glob.glob(r + r"\**\CoreAudioToolbox.dll", recursive=True)]
print("found:", found)
ok = False
for dll in found:
    try:
        os.add_dll_directory(os.path.dirname(dll))
        lib = C.WinDLL(dll, winmode=0x8)
    except OSError as e:
        print(dll, "did not load:", e); continue
    lib.AudioConverterSetProperty.argtypes = [C.c_void_p, C.c_uint32, C.c_uint32, C.c_void_p]
    for fmt in ("aac ", "aace", "aacl"):
        src = ASBD(48000, cc("lpcm"), 1 | 8, 8, 1, 8, 2, 32, 0)
        dst = ASBD(48000, cc(fmt), 0, 0, 480 if fmt != "aac " else 0, 0, 2, 0, 0)
        conv = C.c_void_p()
        s = lib.AudioConverterNew(C.byref(src), C.byref(dst), C.byref(conv))
        print(f"{dll}: {fmt!r} AudioConverterNew = {s}")
        if s: continue
        rate = C.c_uint32(128000)
        print("  bitrate:", lib.AudioConverterSetProperty(conv, cc("brat"), 4, C.byref(rate)))
        got = ASBD(); n = C.c_uint32(C.sizeof(got))
        lib.AudioConverterGetProperty(conv, cc("acod"), C.byref(n), C.byref(got)); print("  frames per packet:", got.fpp)
        n = C.c_uint32(0); w = C.c_uint32()
        lib.AudioConverterGetPropertyInfo(conv, cc("cmgc"), C.byref(n), C.byref(w)); cookie = C.create_string_buffer(max(n.value, 1))
        print("  cookie:", lib.AudioConverterGetProperty(conv, cc("cmgc"), C.byref(n), cookie), cookie.raw[:n.value].hex())
        fpp = got.fpp or 1024; t = [0]; keep = []
        CB = C.CFUNCTYPE(C.c_int32, C.c_void_p, C.POINTER(C.c_uint32), C.POINTER(BufList), C.c_void_p, C.c_void_p)
        def feed(_c, n, bl, _d, _u):
            f = n[0]
            a = (C.c_float * (f * 2))(*[0.3 * math.sin(2 * math.pi * 440 * (t[0] + i // 2) / 48000) for i in range(f * 2)])
            keep.append(a); t[0] += f
            bl[0].b.ch = 2; bl[0].b.size = f * 8; bl[0].b.data = C.cast(a, C.c_void_p).value
            return 0
        cb = CB(feed); sizes = []; err = 0
        for _ in range(100):
            out = C.create_string_buffer(4096); bl = BufList(1, Buf(2, 4096, C.cast(out, C.c_void_p).value)); d = Desc(); n = C.c_uint32(1)
            err = lib.AudioConverterFillComplexBuffer(conv, cb, None, C.byref(n), C.byref(bl), C.byref(d))
            if err: break
            sizes.append(d.size)
        print("  encode:", err, "packets", len(sizes), "bytes", sizes[:8])
        if fmt == "aace" and len(sizes) == 100: ok = True
print("AAC-ELD:", "YES" if ok else "NO")
