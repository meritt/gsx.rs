import base64
import csv
import hashlib
import io
import json
import os
import plistlib
import re
import shutil
import stat
import struct
import subprocess
import sys
import tarfile
import zipfile
from email import policy
from email.parser import BytesParser
from pathlib import Path
from tempfile import TemporaryDirectory

from release import CRATE, CRATES_IO, NPM, release_names, require

ROOT = Path(__file__).resolve().parent.parent
CORE = ROOT / "crates/gsx-core"
SOURCE_NOTICES = ("LICENSE", "LICENSE-markdown-rs", "LICENSE-punycode", "LICENSE-twitter-text", "LICENSE-unicode")
APPLE = ("aarch64-apple-darwin", "x86_64-apple-darwin")
FRAMEWORK = "GSXFFI.xcframework"
MACHO_ARCH = {"arm64": 0x0100000C, "x86_64": 0x01000007}
ELF_ARCH = {"aarch64": 183, "x86_64": 62}
NATIVE = {
    "addr2line-0.27.1": "LICENSE-MIT",
    "adler2-2.0.1": "LICENSE-MIT",
    "gimli-0.34.0": "LICENSE-MIT",
    "memchr-2.8.3": "LICENSE-MIT",
    "miniz_oxide-0.9.1": "LICENSE-MIT.md",
    "object-0.39.1": "LICENSE-MIT",
}
RUNTIME = {
    "cfg-if-1.0.4": "LICENSE-MIT",
    "hashbrown-0.17.1": "LICENSE-MIT",
    "libc-0.2.189": "LICENSE-MIT",
    "rustc-demangle-0.1.28": "LICENSE-MIT",
}
CARGO_LICENSES = {
    "Apache-2.0 OR MIT": ("LICENSE-MIT",),
    "MIT OR Apache-2.0": ("LICENSE-MIT",),
    "(MIT OR Apache-2.0) AND Unicode-3.0": ("LICENSE-MIT", "LICENSE-UNICODE"),
    "Unicode-3.0": ("LICENSE",),
}


def command(tool, *args, temp=None):
    env = None if temp is None else os.environ | {"TMPDIR": str(temp)}
    return subprocess.check_output([os.environ.get(tool.upper(), tool), *args], cwd=ROOT, env=env, text=True).strip()


def cargo_notices(package, target):
    metadata = json.loads(command("cargo", "metadata", "--locked", "--format-version", "1", "--filter-platform", target))
    registry = {
        f"{item['name']} v{item['version']}": item
        for item in metadata["packages"]
        if item["source"] == CRATES_IO
    }
    tree = command(
        "cargo", "tree", "--locked", "-p", package, "--target", target,
        "-e", "normal,no-proc-macro", "--prefix", "none", "--format", "{p}",
    )
    for node in sorted({line.removesuffix(" (*)") for line in tree.splitlines()}):
        if node.split()[0] in (CRATE, package):
            continue
        require(node in registry, f"review the distribution notices for {node}")
        item = registry[node]
        selected = CARGO_LICENSES.get(item["license"])
        require(selected is not None, f"review the distribution license for {node}: {item['license']}")
        folder = Path(item["manifest_path"]).parent
        notices = sorted(path.name for path in folder.glob("NOTICE*") if path.is_file())
        for filename in (*selected, *notices):
            yield f"cargo/{item['name']}-{item['version']}/{filename}", (folder / filename).read_bytes()


def rust_notices(wasm):
    sysroot = Path(command("rustc", "--print", "sysroot"))
    library = sysroot / "lib/rustlib/src/rust/library"
    require(library.is_dir(), "Rust runtime notices require the rust-src component")
    doc = sysroot / "share/doc/rust"
    for filename in ("MIT.txt", "Unicode-3.0.txt"):
        yield f"rust/{filename}", (doc / "licenses" / filename).read_bytes()
    yield "rust/COPYRIGHT-library.html", (doc / "COPYRIGHT-library.html").read_bytes()
    yield "rust/compiler-builtins/LICENSE.txt", (library / "compiler-builtins/LICENSE.txt").read_bytes()
    yield "rust/compiler-builtins/libm/LICENSE.txt", (library / "compiler-builtins/libm/LICENSE.txt").read_bytes()
    packages = RUNTIME | ({"dlmalloc-0.2.14": "LICENSE-MIT"} if wasm else NATIVE)
    for package, filename in packages.items():
        yield f"rust/{package}/{filename}", (library / "vendor" / package / filename).read_bytes()


def wheel_platform(platform):
    with Path(__file__).with_name("wheel-platforms.txt").open(encoding="ascii") as platforms:
        macos = platforms.readline().strip()
    if platform == macos:
        return APPLE, "libgsx.dylib"
    linux = re.fullmatch(r"(manylinux|musllinux)_\d+_\d+_(aarch64|x86_64)", platform)
    require(linux is not None, f"unexpected wheel platform {platform}")
    family, arch = linux.groups()
    target_env = "gnu" if family == "manylinux" else "musl"
    return (f"{arch}-unknown-linux-{target_env}",), "libgsx.so"


def binary_notices(product, version, platform):
    wasm = product == "npm"
    targets = ("wasm32-unknown-unknown",) if wasm else APPLE
    prefix = f"{FRAMEWORK}/" if product == "swift" else ""
    license_dir = "licenses/"
    if product == "python":
        targets, _ = wheel_platform(platform)
        license_dir = f"gsx-{version}.dist-info/licenses/"

    notices = {name: (ROOT / "LICENSE" if name == "LICENSE" else CORE / name).read_bytes() for name in SOURCE_NOTICES}
    package = "gsx-wasm" if wasm else "gsx-ffi"
    for target in targets:
        notices.update(cargo_notices(package, target))
    notices.update(rust_notices(wasm))
    paths = {
        (f"{prefix}LICENSE" if name == "LICENSE" and product != "python" else f"{prefix}{license_dir}{name}"): data
        for name, data in notices.items()
    }
    return paths, tuple(sorted(notices))


def inventory(product, version, platform):
    if product == "crate":
        require((CORE / "LICENSE").read_bytes() == (ROOT / "LICENSE").read_bytes(), "crate LICENSE differs from root")
        expected = {name: (CORE / name).read_bytes() for name in SOURCE_NOTICES}
        expected["Cargo.toml.orig"] = (CORE / "Cargo.toml").read_bytes()
        expected.update((path.relative_to(CORE).as_posix(), path.read_bytes()) for path in (CORE / "src").rglob("*.rs"))
        expected.update({"Cargo.toml": None, "Cargo.lock": None, ".cargo_vcs_info.json": None})
        return expected, SOURCE_NOTICES

    expected, licenses = binary_notices(product, version, platform)
    if product == "npm":
        expected.update({"gsx.js": None, "gsx.wasm": None, "package.json": None})
        expected["gsx.d.ts"] = (ROOT / "packages/npm/src/gsx.d.ts").read_bytes()
        expected["gsx-1.schema.json"] = (ROOT / "schema/gsx-1.schema.json").read_bytes()
    elif product == "swift":
        prefix = f"{FRAMEWORK}/"
        slice_path = f"{prefix}macos-arm64_x86_64/"
        expected.update({f"{prefix}Info.plist": None, f"{slice_path}libgsx.a": None})
        for name in ("gsx.h", "module.modulemap"):
            expected[f"{slice_path}Headers/GSXFFI/{name}"] = (ROOT / "crates/gsx-ffi/include" / name).read_bytes()
    else:
        _, library = wheel_platform(platform)
        info = f"gsx-{version}.dist-info/"
        for name in ("__init__.py", "py.typed"):
            expected[f"gsx/{name}"] = (ROOT / "packages/python/src/gsx" / name).read_bytes()
        expected.update({f"gsx/{library}": None, **{f"{info}{name}": None for name in ("METADATA", "WHEEL", "RECORD")}})
    return expected, licenses


def project_fields():
    manifest = (ROOT / "packages/python/pyproject.toml").read_text(encoding="utf-8")
    return dict(re.findall(r'^([a-z-]+) = "([^"\n]+)"$', manifest, re.MULTILINE))


def wheel_headers(version, platform, licenses):
    fields = project_fields()
    require(fields["version"] == version, f"wheel version {fields['version']} differs from Cargo.toml {version}")
    metadata = [
        ("Metadata-Version", "2.4"), ("Name", fields["name"]), ("Version", version), ("Summary", fields["description"]),
        ("Requires-Python", fields["requires-python"]), ("License-Expression", fields["license"]),
        *(("License-File", name) for name in licenses), ("Project-URL", "Repository, https://github.com/meritt/gsx.rs"),
    ]
    wheel = [
        ("Wheel-Version", "1.0"), ("Generator", "gsx-xtask"), ("Root-Is-Purelib", "false"),
        ("Tag", f"py3-none-{platform}"),
    ]
    return {"METADATA": metadata, "WHEEL": wheel}


def stage(product, tree, version, platform):
    notices, licenses = binary_notices(product, version, platform)
    for path, data in notices.items():
        dest = tree / path
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(data)
    if product == "python":
        info = tree / f"gsx-{version}.dist-info"
        for name, fields in wheel_headers(version, platform, licenses).items():
            (info / name).write_text("".join(f"{key}: {value}\n" for key, value in fields), encoding="utf-8")


def record_fields(data):
    digest = base64.urlsafe_b64encode(hashlib.sha256(data).digest()).decode("ascii").rstrip("=")
    return f"sha256={digest}", str(len(data))


def check_wheel(read, members, version, platform, licenses):
    info = f"gsx-{version}.dist-info"
    for name, expected in wheel_headers(version, platform, licenses).items():
        message = BytesParser(policy=policy.default).parsebytes(read(f"{info}/{name}"))
        require(list(message.items()) == expected, f"{info}/{name} does not match the package metadata")
    record = f"{info}/RECORD"
    rows = list(csv.reader(io.StringIO(read(record).decode("utf-8"))))
    require(all(len(row) == 3 for row in rows), "invalid wheel RECORD row")
    require(len(rows) == len(members) and {row[0] for row in rows} == members, "RECORD entries differ from ZIP members")
    for name, digest, size in rows:
        if name == record:
            require(digest == size == "", "RECORD must leave its own hash and size blank")
            continue
        data = read(name)
        require((digest, size) == record_fields(data), f"RECORD hash or size differs for {name}")
    targets, library = wheel_platform(platform)
    binary = read(f"gsx/{library}")
    if platform.startswith("macosx_"):
        minimum = platform.removeprefix("macosx_").removesuffix("_universal2").replace("_", ".")
        check_apple(binary, library, minimum=minimum)
    else:
        check_elf(binary, platform, targets[0].split("-", 1)[0])


def check_apple(data, name, minimum=None):
    with TemporaryDirectory(prefix="gsx-native-") as temp:
        directory = Path(temp)
        binary = directory / name
        binary.write_bytes(data)
        require(sorted(command("lipo", "-archs", str(binary), temp=temp).split()) == sorted(MACHO_ARCH),
                f"{name}: expected arm64 and x86_64 slices")
        for arch, cpu in MACHO_ARCH.items():
            thin = directory / arch
            command("lipo", "-thin", arch, str(binary), "-output", str(thin), temp=temp)
            with thin.open("rb") as file:
                header = file.read(32)
            if minimum is None:
                require(header.startswith(b"!<arch>\n") and command("lipo", "-archs", str(thin), temp=temp) == arch,
                        f"{name}: {arch} slice is not a matching static archive")
            else:
                require(len(header) == 32 and header[:4] == b"\xcf\xfa\xed\xfe"
                        and struct.unpack_from("<I", header, 4)[0] == cpu
                        and struct.unpack_from("<I", header, 12)[0] == 6,
                        f"{name}: {arch} slice is not a matching Mach-O dylib")
                install_name = command("otool", "-D", str(thin), temp=temp).splitlines()
                require(install_name[1:] == [f"@rpath/{name}"], f"{name}: wrong {arch} install name")
                build = command("vtool", "-show-build", str(thin), temp=temp)
                require(re.findall(r"^\s*platform\s+(\S+)$", build, re.M) == ["MACOS"]
                        and re.findall(r"^\s*minos\s+(\S+)$", build, re.M) == [minimum],
                        f"{name}: {arch} deployment target does not match macOS {minimum}")
        if minimum is not None:
            command("codesign", "--verify", "--strict", "--all-architectures", str(binary), temp=temp)


def check_elf(data, platform, arch):
    require(len(data) >= 64 and data[:7] == b"\x7fELF\x02\x01\x01"
            and struct.unpack_from("<HHI", data, 16) == (3, ELF_ARCH[arch], 1),
            f"libgsx.so: expected an ELF64 shared library for {arch}")
    with TemporaryDirectory(prefix="gsx-native-") as temp:
        library = Path(temp) / "libgsx.so"
        library.write_bytes(data)
        if sys.platform == "darwin":
            headers = command("xcrun", "llvm-objdump", "-p", str(library), temp=temp)
            needed = re.findall(r"^\s*NEEDED\s+(\S+)", headers, re.MULTILINE)
        else:
            needed = re.findall(r"\(NEEDED\).*?\[([^\]]+)\]", command("readelf", "-dW", str(library)))
    glibc = "libc.so.6" in needed
    musl = any(name == "libc.so" or name == f"libc.musl-{arch}.so.1" or name == f"ld-musl-{arch}.so.1"
               for name in needed)
    require((glibc, musl) == (platform.startswith("manylinux_"), platform.startswith("musllinux_")),
            f"libgsx.so: {platform} disagrees with ELF dependencies {needed}")


def check_members(entries, expected):
    members = set()
    directories = set()
    for name, is_directory, is_file, size in entries:
        require(is_directory or is_file, f"{name}: expected a regular file or directory")
        require(name not in members and name not in directories, f"duplicate member {name}")
        require(size <= 64 * 1024 * 1024, f"archive member too large: {name}")
        (directories if is_directory else members).add(name)
    missing, extra = expected.keys() - members, members - expected.keys()
    require(not missing and not extra, f"archive members differ: missing={sorted(missing)}, unexpected={sorted(extra)}")
    require(all(any(name.startswith(directory + "/") for name in members) for directory in directories),
            "archive has an unexpected directory")
    return members


def compare_files(read, expected):
    for name, source in expected.items():
        if source is not None:
            require(read(name) == source, f"{name} differs from its source")


def check_crate(read, members, prefix, version):
    vcs = json.loads(read(prefix + ".cargo_vcs_info.json"))
    require(isinstance(vcs, dict) and isinstance(vcs.get("git"), dict), "crate lacks Cargo Git source metadata")
    git = vcs["git"]
    require(git.get("dirty", False) is False, "crate was packaged from a dirty source")
    source = command("git", "rev-parse", "--verify", "HEAD^{commit}")
    require(git.get("sha1") == source, f"crate source commit {git.get('sha1')} differs from checkout {source}")
    checkout = Path(command("git", "rev-parse", "--show-toplevel")).resolve()
    require(vcs.get("path_in_vcs") == CORE.relative_to(checkout).as_posix(), "crate path_in_vcs differs from checkout")

    with TemporaryDirectory(prefix="gsx-crate-") as temp:
        directory = Path(temp)
        for name in sorted(members):
            dest = directory / name
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes(read(name))
        crate = directory / prefix.rstrip("/")
        manifest = crate / "Cargo.toml"
        host = command("rustc", "--print", "host-tuple")
        reference = json.loads(command("cargo", "metadata", "--offline", "--locked", "--no-deps", "--format-version", "1"))
        expected = next(item for item in reference["packages"] if item["name"] == CRATE)
        metadata = json.loads(command("cargo", "metadata", "--offline", "--locked", "--format-version", "1",
                                      "--filter-platform", host, "--manifest-path", str(manifest)))
        local = [item for item in metadata["packages"] if item["source"] is None]
        require(len(local) == 1 and Path(local[0]["manifest_path"]).resolve() == manifest.resolve()
                and Path(metadata["workspace_root"]).resolve() == crate.resolve()
                and metadata["workspace_members"] == [local[0]["id"]]
                and all(item["source"] in (None, CRATES_IO) for item in metadata["packages"]),
                "crate Cargo metadata contains unexpected packages or sources")
        package = local[0]
        for field in ("name", "version", "edition", "rust_version", "license", "dependencies", "features", "links"):
            require(package[field] == expected[field], f"crate Cargo.toml differs from workspace metadata for {field}")
        targets = package["targets"]
        require(len(targets) == 1 and targets[0]["kind"] == ["lib"] and targets[0]["crate_types"] == ["lib"]
                and targets[0]["name"] == "gsx_core"
                and Path(targets[0]["src_path"]).resolve() == (crate / "src/lib.rs").resolve(),
                "crate Cargo.toml must expose the packaged Rust library")
        print(command("cargo", "run", "--offline", "--quiet", "--manifest-path",
                      str(crate_consumer(directory, crate, version)), "--target-dir", str(directory / "target"), temp=temp))


def crate_consumer(directory, crate, version):
    consumer = directory / "consumer"
    (consumer / "src").mkdir(parents=True)
    manifest = consumer / "Cargo.toml"
    manifest.write_text(
        '[package]\nname = "gsx-package-consumer"\nversion = "0.0.0"\nedition = "2024"\n\n'
        f'[dependencies]\ngsx-core = {{ path = "../{crate.name}" }}\n',
        encoding="utf-8",
    )
    shutil.copyfile(crate / "Cargo.lock", consumer / "Cargo.lock")
    (consumer / "src/main.rs").write_text(
        'fn main() {\n'
        f'    assert_eq!(gsx_core::VERSION, "{version}");\n'
        '    let source = "Hello **crate**";\n'
        '    let document = gsx_core::document::parse(source, &[]).unwrap();\n'
        '    assert_eq!(gsx_core::serialize::serialize(&document), source);\n'
        '    println!("unpacked crate: parse and serialize passed");\n'
        '}\n',
        encoding="utf-8",
    )
    return manifest


def check(product, path, version, *, data=None):
    platform = ""
    if product == "python":
        prefix = f"gsx-{version}-py3-none-"
        platform = path.name.removeprefix(prefix).removesuffix(".whl")
        require(path.name == f"{prefix}{platform}.whl", f"unexpected wheel filename {path.name}")
    else:
        name = release_names(version)[product]
        require(path.name == name, f"expected {name}, got {path.name}")
    expected, licenses = inventory(product, version, platform)
    if product in ("crate", "npm"):
        prefix = f"{CRATE}-{version}/" if product == "crate" else "package/"
        expected = {prefix + name: data for name, data in expected.items()}
        with tarfile.open(path, "r:gz") as archive:
            members = check_members(
                ((item.name, item.isdir(), item.isreg(), item.size) for item in archive), expected,
            )

            def read(name):
                with archive.extractfile(name) as member:
                    return member.read()

            compare_files(read, expected)
            if product == "npm":
                manifest = json.loads(read("package/package.json"))
                require(manifest["version"] == version and manifest["name"] == NPM, "wrong npm identity")
                require(manifest["license"] == project_fields()["license"], "wrong npm distribution license expression")
                require(read("package/gsx.wasm").startswith(b"\0asm"), "npm payload is missing Wasm")
            else:
                check_crate(read, members, prefix, version)
    else:
        with zipfile.ZipFile(path if data is None else io.BytesIO(data)) as archive:
            members = check_members((zip_entry(item) for item in archive.infolist()), expected)
            compare_files(archive.read, expected)
            if product == "python":
                check_wheel(archive.read, members, version, platform, licenses)
            else:
                libraries = plistlib.loads(archive.read(f"{FRAMEWORK}/Info.plist"))["AvailableLibraries"]
                require(len(libraries) == 1 and libraries[0]["LibraryIdentifier"] == "macos-arm64_x86_64"
                        and libraries[0]["LibraryPath"] == "libgsx.a" and libraries[0]["HeadersPath"] == "Headers"
                        and libraries[0]["SupportedPlatform"] == "macos"
                        and set(libraries[0]["SupportedArchitectures"]) == {"arm64", "x86_64"},
                        "XCFramework Info.plist does not name the universal macOS library")
                check_apple(archive.read(f"{FRAMEWORK}/macos-arm64_x86_64/libgsx.a"), "libgsx.a")
    size = path.stat().st_size if data is None else len(data)
    print(f"{path.name}: {len(members)} files, {len(licenses)} license and notice files, {size} bytes")


def zip_entry(item):
    kind = stat.S_IFMT(item.external_attr >> 16)
    directory = item.is_dir()
    return (
        item.filename.rstrip("/") if directory else item.filename,
        directory and kind in (0, stat.S_IFDIR),
        not directory and kind in (0, stat.S_IFREG),
        item.file_size,
    )


def zip_wheel(tree, archive, version):
    files = {path.relative_to(tree).as_posix(): path.read_bytes() for path in tree.rglob("*") if path.is_file()}
    files = dict(sorted(files.items()))
    record = f"gsx-{version}.dist-info/RECORD"
    rows = [(name, *record_fields(data)) for name, data in files.items()] + [(record, "", "")]
    files[record] = "".join(f"{','.join(row)}\n" for row in rows).encode("ascii")
    with zipfile.ZipFile(archive, "x", compression=zipfile.ZIP_DEFLATED) as output:
        for name, data in files.items():
            member = zipfile.ZipInfo(name, (1980, 1, 1, 0, 0, 0))
            member.create_system = 3
            member.external_attr = (stat.S_IFREG | 0o644) << 16
            output.writestr(member, data, compress_type=zipfile.ZIP_DEFLATED)


def stage_swift_consumer(source, archive, consumer, driver):
    text = (source / "Package.swift").read_text(encoding="utf-8")
    remote = '.binaryTarget(name: "GSXFFI", url: release.url, checksum: release.checksum)'
    require(text.count(remote) == 1, f"Package.swift needs one {remote}")
    local = '.binaryTarget(name: "GSXFFI", path: "GSXFFI.xcframework.zip")'
    platform = re.search(r'^    platforms: \[\.macOS\("[0-9.]+"\)\],$', text, re.M)
    require(platform is not None, "Package.swift needs a macOS platform")
    package = consumer / "gsx"
    for name in ("Sources", "Tests"):
        shutil.copytree(source / "packages/swift" / name, package / "packages/swift" / name)
    shutil.copyfile(archive, package / "GSXFFI.xcframework.zip")
    (package / "Package.swift").write_text(text.replace(remote, local), encoding="utf-8")
    app = consumer / "app"
    (app / "Sources/App").mkdir(parents=True)
    (app / "Package.swift").write_text(f"""{text.splitlines()[0]}
import PackageDescription

let package = Package(
    name: "App",
{platform[0]}
    dependencies: [.package(path: "../gsx")],
    targets: [.executableTarget(name: "App", dependencies: [.product(name: "GSX", package: "gsx")])]
)
""", encoding="utf-8")
    shutil.copyfile(driver, app / "Sources/App/main.swift")


if __name__ == "__main__":
    try:
        mode, *args = sys.argv[1:]
        if mode == "zip":
            tree, archive, version = args
            zip_wheel(Path(tree), Path(archive), version)
        elif mode == "stage-swift-consumer":
            stage_swift_consumer(*map(Path, args))
        else:
            product, path, version, platform = args
            if mode == "stage":
                stage(product, Path(path), version, platform)
            else:
                check(product, Path(path), version)
    except (OSError, ValueError, KeyError, subprocess.CalledProcessError, tarfile.TarError, zipfile.BadZipFile) as error:
        sys.exit(f"package: {error}")
