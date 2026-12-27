"""Makes ../APKEditor-1.4.9-names.jar: three classes of APKEditor that call QuickName.of(File)
instead of File.getCanonicalFile(), and nothing else changed. Also ../APKEditor-1.4.9-write.jar
from BlockInputSource.java. Needs Python 3 and a JDK (javac). Run it again when APKEditor is
updated; it stops when the classes do not look as expected."""
import hashlib, pathlib, struct, subprocess, tempfile, zipfile

HERE = pathlib.Path(__file__).resolve().parent
PACKAGE = "com/reandroid/dex/smali/"
CALLS = {"DirectoryEntry": 2, "FileEntry": 1, "FileSystemEntry": 1}
BLOCK = "com/reandroid/archive/BlockInputSource"
# Of the class that BlockInputSource.java was made from: when it is another one, compare them first
BLOCK_SHA256 = "d1800d4a9433e57045e78e7a91725667d73e28f85b1466253e9232abed8cc87a"
WRITE_NOTICE = """BlockInputSource is from APKEditor 1.4.9 (https://github.com/REAndroid/APKEditor, Apache License 2.0),
changed by rapps: what is stored uncompressed is collected before it is written.
"""
NOTICE = """These classes are from APKEditor 1.4.9 (https://github.com/REAndroid/APKEditor, Apache License 2.0),
changed by rapps: they call QuickName.of(File) instead of File.getCanonicalFile().
QuickName is part of rapps.
"""


def patch(b, calls):
    count, at, pool, i = struct.unpack(">H", b[8:10])[0], 10, [None], 1
    size = {3: 4, 4: 4, 5: 8, 6: 8, 7: 2, 8: 2, 9: 4, 10: 4, 11: 4, 12: 4, 15: 3, 16: 2, 17: 4, 18: 4, 19: 2, 20: 2}
    while i < count:
        tag = b[at]
        n, skip = (struct.unpack(">H", b[at + 1:at + 3])[0], 3) if tag == 1 else (size[tag], 1)
        pool.append((tag, b[at + skip:at + skip + n]))
        at, i = at + skip + n, i + 1
        if tag in (5, 6):  # these take two places
            pool.append(None)
            i += 1
    two = lambda x: struct.unpack(">HH", x)
    one = lambda x: struct.unpack(">H", x)[0]

    def is_call(e):
        if not e or e[0] != 10:
            return False
        owner, name = two(e[1])
        return pool[one(pool[owner][1])][1] == b"java/io/File" and pool[two(pool[name][1])[0]][1] == b"getCanonicalFile"

    old = [k for k, e in enumerate(pool) if is_call(e)]
    assert len(old) == 1
    text = lambda x: b"\x01" + struct.pack(">H", len(x)) + x
    new = text((PACKAGE + "QuickName").encode()) + b"\x07" + struct.pack(">H", count) + text(b"of") + text(b"(Ljava/io/File;)Ljava/io/File;")
    new += b"\x0c" + struct.pack(">HH", count + 2, count + 3) + b"\x0a" + struct.pack(">HH", count + 1, count + 4)
    virtual, static = b"\xb6" + struct.pack(">H", old[0]), b"\xb8" + struct.pack(">H", count + 5)
    assert b[at:].count(virtual) == calls
    return b[:8] + struct.pack(">H", count + 6) + b[10:at] + new + b[at:].replace(virtual, static)


with tempfile.TemporaryDirectory() as t, zipfile.ZipFile(HERE.parent / "APKEditor-1.4.9.jar") as jar:
    subprocess.run(["javac", "--release", "8", "-Xlint:-options", "-d", t, str(HERE / "QuickName.java")], check=True)
    files = {"NOTICE-names.txt": NOTICE.encode(), PACKAGE + "QuickName.class": (pathlib.Path(t) / PACKAGE / "QuickName.class").read_bytes()}
    for name, calls in CALLS.items():
        path = f"{PACKAGE}SmaliFileNameFactory${name}.class"
        files[path] = patch(jar.read(path), calls)
    assert hashlib.sha256(jar.read(BLOCK + ".class")).hexdigest() == BLOCK_SHA256
    subprocess.run(["javac", "--release", "8", "-Xlint:-options", "-cp", str(HERE.parent / "APKEditor-1.4.9.jar"), "-d", t, str(HERE / "BlockInputSource.java")], check=True)
    write = {"NOTICE-write.txt": WRITE_NOTICE.encode(), BLOCK + ".class": (pathlib.Path(t) / (BLOCK + ".class")).read_bytes()}
for name, all in ("names", files), ("write", write):
    with zipfile.ZipFile(HERE.parent / f"APKEditor-1.4.9-{name}.jar", "w", zipfile.ZIP_DEFLATED) as out:
        for path, data in all.items():
            out.writestr(zipfile.ZipInfo(path, (1980, 1, 1, 0, 0, 0)), data, zipfile.ZIP_DEFLATED)
