import argparse
import hashlib
import json
import os
import re
import stat
import subprocess
import zipfile
from pathlib import Path
from tempfile import TemporaryDirectory

MANIFEST = "release-manifest.json"
SUMS = "SHA256SUMS"
FORMAT = "gsx-release/1"
CRATE = "gsx-core"
NPM = "@meritt/gsx-wasm"
PYPI = "gsx"
CRATES_IO = "registry+https://github.com/rust-lang/crates.io-index"
MAX_ARCHIVE = 64 * 1024 * 1024


def require(condition, message):
    if not condition:
        raise ValueError(message)


def sha256(data):
    return hashlib.sha256(data).hexdigest()


def positive(value):
    return type(value) is int and value > 0


def digest(value):
    return isinstance(value, str) and re.fullmatch(r"[0-9a-f]{64}", value) is not None


def json_object(pairs):
    result = {}
    for key, value in pairs:
        require(key not in result, f"duplicate JSON key {key!r}")
        result[key] = value
    return result


def decode(data):
    return json.loads(data, object_pairs_hook=json_object)


def checkout_head(directory):
    return subprocess.check_output(["git", "-C", directory, "rev-parse", "HEAD"], text=True).strip()


def release_names(version):
    require(re.fullmatch(r"[0-9]+\.[0-9]+\.[0-9]+", version), "expected a release version (X.Y.Z)")
    platforms = Path(__file__).with_name("wheel-platforms.txt").read_text(encoding="ascii").splitlines()
    return {
        "crate": f"{CRATE}-{version}.crate",
        "npm": f"gsx-v{version}-npm.tgz",
        "swift": f"gsx-v{version}-xcframework.zip",
        **{f"wheel-{platform}": f"{PYPI}-{version}-py3-none-{platform}.whl" for platform in platforms},
    }


def by_role(entries, names):
    require(isinstance(entries, list), "members must be an array")
    roles = {}
    for entry in entries:
        role = entry["role"]
        require(role in names, f"unexpected role {role!r}")
        require(role not in roles, f"duplicate role {role!r}")
        roles[role] = entry
    missing = names.keys() - roles.keys()
    require(not missing, f"missing roles: {', '.join(sorted(missing))}")
    return roles


def candidate(identity):
    source = identity["source"]
    require(isinstance(source, str) and re.fullmatch(r"[0-9a-f]{40}", source), "expected a full source commit")
    require(all(positive(identity[key]) for key in ("repository_id", "run_id", "run_attempt")),
            "expected positive repository ID, run ID and attempt")


PRODUCERS = {
    "crate": "test",
    "npm": "npm",
    "swift": "build",
    "wheel-macosx_11_0_universal2": "python",
    "wheel-manylinux_2_28_x86_64": "wheel",
    "wheel-manylinux_2_28_aarch64": "wheel",
    "wheel-musllinux_1_2_x86_64": "wheel",
    "wheel-musllinux_1_2_aarch64": "wheel",
}


def exact_directory(directory, expected):
    require(not directory.is_symlink() and directory.is_dir(), f"{directory}: expected a real directory")
    names = {path.name for path in directory.iterdir()}
    expected = set(expected)
    require(names == expected,
            f"{directory}: missing={sorted(expected - names)}, unexpected={sorted(names - expected)}")


def read_file(path, size=None):
    metadata = path.lstat()
    require(stat.S_ISREG(metadata.st_mode), f"{path}: expected a regular file")
    if size is not None:
        require(metadata.st_size == size, f"{path}: package size mismatch")
        with path.open("rb") as file:
            return file.read(size + 1)
    return path.read_bytes()


def read_member(directory, entry):
    path = directory / entry["name"]
    data = read_file(path, entry["size"])
    require(len(data) == entry["size"] and sha256(data) == entry["sha256"], f"{path}: package size or SHA-256 mismatch")
    return data


def checksums(entries):
    return "".join(f"{entry['sha256']}  {entry['name']}\n" for entry in entries).encode("ascii")


def encode_manifest(manifest):
    return (json.dumps(manifest, indent=2, sort_keys=True) + "\n").encode("ascii")


def member(role, name, size, checksum):
    product = {"crate": "crate", "npm": "npm", "swift": "xcframework"}.get(role, "wheel")
    entry = {"role": role, "product": product, "name": name, "size": size, "sha256": checksum}
    if role == "swift":
        entry["swiftpm_checksum"] = checksum
    return entry


def assembly_manifest(version, identity, needs, artifacts):
    candidate(identity)
    names = release_names(version)
    require(names.keys() == PRODUCERS.keys(), "release roles differ from the candidate producer graph")
    require(all(needs[job]["result"] == "success" for job in PRODUCERS.values()),
            "package production did not succeed")
    seen_artifacts, entries = set(), []
    for role, name in names.items():
        job = PRODUCERS[role]
        outputs = needs[job]["outputs"]
        if job == "wheel":
            outputs = decode(outputs[role.removeprefix("wheel-")])
        artifact_id = int(outputs["artifact_id"])
        expected = outputs["artifact_digest"]
        require(positive(artifact_id) and artifact_id not in seen_artifacts, f"{role}: invalid or repeated artifact ID")
        require(digest(expected), f"{role}: invalid artifact SHA-256")
        seen_artifacts.add(artifact_id)
        artifact = artifacts.get(artifact_id)
        require(artifact is not None and artifact["name"] == name, f"{role}: artifact ID {artifact_id} does not name {name}")
        require(artifact["expired"] is False and artifact["digest"] == f"sha256:{expected}"
                and positive(artifact["size_in_bytes"]), f"{role}: artifact metadata differs from the producer output")
        entry = member(role, name, artifact["size_in_bytes"], expected)
        entries.append(dict(entry, artifact_id=artifact_id, producer=job))
    return dict(identity, format=FORMAT, name=PYPI, version=version, files=entries)


def check_assembly_size(manifest, encoded):
    entries = manifest["files"]
    require(all(positive(entry["size"]) for entry in entries), "invalid release member size")
    size = sum(entry["size"] for entry in entries) + len(encoded) + len(checksums(entries))
    require(size <= MAX_ARCHIVE, "release set members exceed the size limit")


def assemble(manifest, downloads, destination):
    require(not destination.exists() and not destination.is_symlink(), f"{destination}: destination already exists")
    check_assembly_size(manifest, encode_manifest(manifest))
    names = release_names(manifest["version"])
    entries = by_role(manifest["files"], names)
    exact_directory(downloads, names.values())
    files = {}
    for role, name in names.items():
        entry = entries[role]
        require(entry["name"] == name, f"{role}: invalid release member name")
        isolated = downloads / name
        exact_directory(isolated, [name])
        files[name] = read_member(isolated, entry)
    return write_set(destination, manifest, files)


def dist(version, products, wheels, destination):
    names = release_names(version)
    linux = {role for role in names if role.startswith(("wheel-manylinux_", "wheel-musllinux_"))}
    exact_directory(products, (name for role, name in names.items() if role not in linux))
    if wheels is not None:
        exact_directory(wheels, (names[role] for role in linux))
    else:
        names = {role: name for role, name in names.items() if role not in linux}
    require(not destination.is_symlink() and (not destination.exists() or
            destination.is_dir() and not any(destination.iterdir())), f"{destination} is not empty")
    entries, files = [], {}
    for role, name in names.items():
        source = wheels if role in linux else products
        files[name] = data = read_file(source / name)
        require(data, f"{name}: empty archive")
        if role in linux:
            from package import check

            check("python", source / name, version, data=data)
        entries.append(member(role, name, len(data), sha256(data)))
    commit = checkout_head(".")
    dirty = bool(subprocess.check_output(["git", "status", "--porcelain", "--untracked-files=no"]))
    manifest = {"name": PYPI, "version": version, "commit": commit, "dirty": dirty, "files": entries}
    write_set(destination, manifest, files)


def write_set(destination, manifest, files):
    encoded = encode_manifest(manifest)
    destination.parent.mkdir(parents=True, exist_ok=True)
    with TemporaryDirectory(prefix=".gsx-assemble-", dir=destination.parent) as private:
        stage = Path(private) / "release"
        stage.mkdir()
        for name, data in files.items():
            (stage / name).write_bytes(data)
        (stage / SUMS).write_bytes(checksums(manifest["files"]))
        (stage / MANIFEST).write_bytes(encoded)
        stage.rename(destination)
    return sha256(encoded)


def release_set(directory, version):
    names = release_names(version)
    encoded = read_file(directory / MANIFEST)
    manifest = decode(encoded)
    require(manifest["format"] == FORMAT and manifest["name"] == PYPI and manifest["version"] == version,
            "unexpected release identity")
    candidate(manifest)
    roles = by_role(manifest["files"], names)
    for role, name in names.items():
        entry = roles[role]
        require(entry["name"] == name and positive(entry["size"]) and digest(entry["sha256"]),
                f"{role}: invalid release member identity")
    return manifest, encoded, roles


def verify_release(directory, version, source):
    manifest, _, roles = release_set(directory, version)
    require(manifest["source"] == source, f"release set was built from {manifest['source']}, expected {source}")
    verify_members(directory, roles.values())
    swift = roles["swift"]
    package = Path("Package.swift").read_text(encoding="utf-8")
    require(f"/download/v{version}/{swift['name']}\"" in package and f"checksum: \"{swift['sha256']}\"" in package,
            "Package.swift does not pin the release set's Swift ZIP")


def verify_members(directory, entries):
    exact_directory(directory, [MANIFEST, SUMS, *(entry["name"] for entry in entries)])
    require(read_file(directory / SUMS) == checksums(entries), "checksum list differs from the manifest")
    return {entry["name"]: read_member(directory, entry) for entry in entries}


def main():
    parser = argparse.ArgumentParser()
    commands = parser.add_subparsers(dest="action", required=True)
    prepare = commands.add_parser("prepare-assembly")
    prepare.add_argument("manifest", type=Path)
    build = commands.add_parser("assemble")
    build.add_argument("manifest", type=Path)
    build.add_argument("downloads", type=Path)
    build.add_argument("destination", type=Path)
    verification = commands.add_parser("verify")
    verification.add_argument("directory", type=Path)
    verification.add_argument("version")
    verification.add_argument("source")
    distribution = commands.add_parser("dist")
    distribution.add_argument("version")
    distribution.add_argument("products", type=Path)
    distribution.add_argument("destination", type=Path)
    distribution.add_argument("--wheels", type=Path)
    args = parser.parse_args()
    try:
        if args.action == "prepare-assembly":
            import tomllib

            identity = {"source": os.environ["GITHUB_SHA"], "repository_id": int(os.environ["GITHUB_REPOSITORY_ID"]),
                        "run_id": int(os.environ["GITHUB_RUN_ID"]), "run_attempt": int(os.environ["GITHUB_RUN_ATTEMPT"])}
            require(checkout_head(".") == identity["source"], "assembly checkout differs from event source")
            version = tomllib.loads(Path("Cargo.toml").read_text(encoding="utf-8"))["workspace"]["package"]["version"]
            needs = decode(os.environ["NEEDS"])
            repo, run_id = os.environ["GITHUB_REPOSITORY"], identity["run_id"]
            pages = decode(subprocess.check_output(
                ["gh", "api", "--paginate", "--slurp", f"repos/{repo}/actions/runs/{run_id}/artifacts?per_page=100"],
                timeout=20,
            ))
            artifacts = {artifact["id"]: artifact for page in pages for artifact in page["artifacts"]}
            expected = assembly_manifest(version, identity, needs, artifacts)
            encoded = encode_manifest(expected)
            check_assembly_size(expected, encoded)
            args.manifest.write_bytes(encoded)
            print(",".join(str(entry["artifact_id"]) for entry in expected["files"]))
        elif args.action == "assemble":
            print(assemble(decode(read_file(args.manifest)), args.downloads, args.destination))
        elif args.action == "verify":
            verify_release(args.directory, args.version, args.source)
        else:
            dist(args.version, args.products, args.wheels, args.destination)
    except (KeyError, OSError, TypeError, ValueError, subprocess.SubprocessError, zipfile.BadZipFile) as error:
        parser.exit(1, f"{parser.prog}: {error}\n")


if __name__ == "__main__":
    main()
