import base64
import hashlib
import json
import os
import re
import shutil
import stat
import subprocess
import sys
import tarfile
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
CRATE = "gsx-core"
CORE = ROOT / "crates" / CRATE
CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
SOURCE_NOTICES = ("LICENSE", "LICENSE-markdown-rs", "LICENSE-punycode", "LICENSE-twitter-text", "LICENSE-unicode")
APPLE = ("aarch64-apple-darwin", "x86_64-apple-darwin")
FRAMEWORK = "GSXFFI.xcframework"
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


def require(condition, message):
    if not condition:
        raise ValueError(message)


def command(tool, *args):
    return subprocess.check_output([os.environ.get(tool.upper(), tool), *args], cwd=ROOT, text=True).strip()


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


def wheel_targets(platform):
    if platform.startswith("macosx_"):
        return APPLE
    linux = re.fullmatch(r"(manylinux|musllinux)_\d+_\d+_(aarch64|x86_64)", platform)
    require(linux is not None, f"unexpected wheel platform {platform}")
    family, arch = linux.groups()
    return (f"{arch}-unknown-linux-{'gnu' if family == 'manylinux' else 'musl'}",)


def binary_notices(product, version, platform):
    wasm = product == "npm"
    targets = ("wasm32-unknown-unknown",) if wasm else APPLE
    prefix = f"{FRAMEWORK}/" if product == "swift" else ""
    license_dir = "licenses/"
    if product == "python":
        targets = wheel_targets(platform)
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


def project_fields():
    manifest = (ROOT / "packages/python/pyproject.toml").read_text(encoding="utf-8")
    return dict(re.findall(r'^([a-z-]+) = "([^"\n]+)"$', manifest, re.MULTILINE))


def wheel_metadata(version, platform, licenses):
    fields = project_fields()
    require(fields["version"] == version, f"wheel version {fields['version']} differs from Cargo.toml {version}")
    metadata = [
        ("Metadata-Version", "2.4"), ("Name", fields["name"]), ("Version", version), ("Summary", fields["description"]),
        ("Requires-Python", fields["requires-python"]), ("License-Expression", fields["license"]),
        *(("License-File", name) for name in licenses), ("Project-URL", "Repository, https://github.com/meritt/gsx.rs"),
        ("Project-URL", f"Documentation, https://github.com/meritt/gsx.rs/blob/v{version}/docs/decisions/bindings.md"),
        ("Description-Content-Type", "text/markdown"),
    ]
    wheel = [
        ("Wheel-Version", "1.0"), ("Generator", "gsx-xtask"), ("Root-Is-Purelib", "false"),
        ("Tag", f"py3-none-{platform}"),
    ]
    description = (ROOT / "packages/python" / fields["readme"]).read_text(encoding="utf-8")

    def headers(fields):
        return "".join(f"{key}: {value}\n" for key, value in fields)

    return {"METADATA": headers(metadata) + "\n" + description, "WHEEL": headers(wheel)}


def stage(product, tree, version, platform):
    notices, licenses = binary_notices(product, version, platform)
    for path, data in notices.items():
        dest = tree / path
        dest.parent.mkdir(parents=True, exist_ok=True)
        dest.write_bytes(data)
    if product == "python":
        info = tree / f"gsx-{version}.dist-info"
        for name, text in wheel_metadata(version, platform, licenses).items():
            (info / name).write_text(text, encoding="utf-8")
        module = tree / "gsx/__init__.py"
        source = module.read_text(encoding="utf-8")
        require(source.count('"@VERSION@"') == 1, "gsx/__init__.py needs one version marker")
        module.write_text(source.replace('"@VERSION@"', json.dumps(version)), encoding="utf-8")


def record_fields(data):
    digest = base64.urlsafe_b64encode(hashlib.sha256(data).digest()).decode("ascii").rstrip("=")
    return f"sha256={digest}", str(len(data))


def check(product, path, version):
    if product == "crate":
        prefix, expected = f"{CRATE}-{version}/", {name: (CORE / name).read_bytes() for name in SOURCE_NOTICES}
        require(expected["LICENSE"] == (ROOT / "LICENSE").read_bytes(), "crate LICENSE differs from root")
    else:
        prefix = "package/" if product == "npm" else ""
        platform = path.name.removeprefix(f"gsx-{version}-py3-none-").removesuffix(".whl")
        expected, _ = binary_notices(product, version, platform)
    if product in ("crate", "npm"):
        with tarfile.open(path, "r:gz") as archive:
            members = {item.name: archive.extractfile(item).read() for item in archive if item.isreg()}
    else:
        with zipfile.ZipFile(path) as archive:
            members = {name: archive.read(name) for name in archive.namelist()}
    wrong = [name for name, data in expected.items() if members.get(prefix + name) != data]
    require(not wrong, f"{path.name}: missing or different notices: {', '.join(wrong)}")
    print(f"{path.name}: {len(members)} files, {len(expected)} license and notice files, {path.stat().st_size} bytes")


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
