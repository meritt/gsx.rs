import argparse
import base64
import hashlib
import io
import json
import os
import struct
import subprocess
import sys
import tarfile
from pathlib import Path
from tempfile import TemporaryDirectory
from time import sleep
from urllib.error import HTTPError, URLError
from urllib.parse import urlsplit
from urllib.request import HTTPRedirectHandler, Request, build_opener, urlopen

from release import (CRATE, CRATES_IO, MANIFEST, NPM, PYPI, authorized_manifest, read_member, release_names, require,
                     sha256, verify_members)

CHANNELS = ("crate", "npm", "pypi")
GITHUB_NPM = "npm.pkg.github.com"


def release_files(directory, version, channel, manifest_sha256, *, preflight):
    manifest, roles = authorized_manifest(directory, version, manifest_sha256)
    entries = [entry for role, entry in roles.items() if role == channel
               or (channel == "pypi" and role.startswith("wheel-"))]
    if preflight:
        verified = verify_members(directory, roles.values())
        return manifest, {entry["name"]: verified[entry["name"]] for entry in entries}
    return manifest, {entry["name"]: read_member(directory, entry) for entry in entries}


def crate_body(data, version):
    prefix = f"{CRATE}-{version}/"
    with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive, TemporaryDirectory() as directory:
        manifest = Path(directory) / "Cargo.toml"
        with archive.extractfile(prefix + "Cargo.toml") as member:
            manifest.write_bytes(member.read())
        result = subprocess.check_output(
            ["cargo", "metadata", "--offline", "--locked", "--no-deps", "--format-version", "1",
             "--manifest-path", str(manifest)],
        )
        package, = json.loads(result)["packages"]
        require(package["name"] == CRATE and package["version"] == version, "unexpected archived crate identity")
        keys = ("name", "features", "authors", "description", "documentation", "homepage", "keywords",
                "categories", "license", "license_file", "repository", "links", "rust_version")
        metadata = {key: package[key] for key in keys}
        metadata.update(vers=version, deps=[], badges={}, readme=None, readme_file=package["readme"])
        if package["readme"]:
            with archive.extractfile(prefix + package["readme"]) as member:
                metadata["readme"] = member.read().decode("utf-8")
        for dep in package["dependencies"]:
            require(dep["source"] == CRATES_IO and dep["registry"] is None,
                    f"{dep['name']}: expected a crates.io dependency")
            metadata["deps"].append({
                "name": dep["name"], "version_req": dep["req"], "features": dep["features"],
                "optional": dep["optional"], "default_features": dep["uses_default_features"],
                "target": dep["target"], "kind": dep["kind"] or "normal", "explicit_name_in_toml": dep["rename"],
            })
    encoded = json.dumps(metadata, separators=(",", ":")).encode("utf-8")
    return struct.pack("<I", len(encoded)) + encoded + struct.pack("<I", len(data)) + data


class PackageRedirect(HTTPRedirectHandler):
    def redirect_request(self, req, fp, code, msg, headers, newurl):
        target = urlsplit(newurl)
        host = target.netloc
        require(target.scheme == "https" and
                (host in {GITHUB_NPM, "pkg-npm.githubusercontent.com", "github-registry-files.githubusercontent.com"}
                 or host.endswith(".blob.core.windows.net")), "unexpected GitHub Packages download redirect")
        return super().redirect_request(req, fp, code, msg, headers, newurl)


def get(url, limit=16 * 1024 * 1024, absent_ok=False, token=None):
    request = Request(url, headers={
        "User-Agent": "gsx-release (https://github.com/meritt/gsx.rs)", "Cache-Control": "no-cache",
    })
    fetch = urlopen
    if token is not None:
        request.add_unredirected_header("Authorization", f"Bearer {token}")
        fetch = build_opener(PackageRedirect()).open
    try:
        with fetch(request, timeout=30) as response:
            require(response.status == 200 and (response.url == url or token is not None and not absent_ok),
                    f"unexpected response from {url}")
            data = response.read(limit + 1)
            require(len(data) <= limit, f"response exceeds expected size from {url}")
            return data
    except HTTPError as error:
        if not (absent_ok and error.code == 404 and error.url == url):
            raise
        error.close()
        return None


def registered_files(channel, version, token=None):
    if channel == "crate":
        index = get(f"https://index.crates.io/gs/x-/{CRATE}", absent_ok=True)
        if index is None:
            return {}
        require(index.strip(), "empty crates.io sparse index entry")
        versions = (json.loads(line) for line in index.splitlines())
        matches = [entry for entry in versions if entry["vers"] == version]
        if not matches:
            return {}
        entry, = matches
        require(entry["name"] == CRATE and entry["yanked"] is False, "unexpected or yanked crate version")
        name = release_names(version)["crate"]
        return {name: (entry["cksum"], f"https://static.crates.io/crates/{CRATE}/{name}")}
    if channel == "npm":
        host = GITHUB_NPM if token is not None else "registry.npmjs.org"
        data = get(f"https://{host}/@meritt%2fgsx-wasm", absent_ok=True, token=token)
        if data is None:
            return {}
        package = json.loads(data)
        require(package["name"] == NPM, "unexpected npm package identity")
        entry = package["versions"].get(version)
        if entry is None:
            return {}
        require(entry["name"] == NPM and entry["version"] == version, "unexpected npm version identity")
        dist = entry["dist"]
        return {release_names(version)["npm"]: (dist["integrity"], dist["tarball"])}
    data = get(f"https://pypi.org/pypi/{PYPI}/{version}/json", absent_ok=True)
    if data is None:
        return {}
    release = json.loads(data)
    require(release["info"]["name"] == PYPI and release["info"]["version"] == version, "unexpected PyPI release identity")
    files = {}
    for entry in release["urls"]:
        name = entry["filename"]
        require(name not in files and entry["yanked"] is False, f"duplicate or yanked PyPI file {name}")
        files[name] = entry["digests"]["sha256"], entry["url"]
    return files


def readback(channel, version, files, token=None):
    remote = registered_files(channel, version, token)
    require(remote.keys() <= files.keys(), f"unexpected published files: {sorted(remote.keys() - files.keys())}")
    host = (GITHUB_NPM if token is not None else
            {"crate": "static.crates.io", "npm": "registry.npmjs.org", "pypi": "files.pythonhosted.org"}[channel])
    for name, (checksum, url) in sorted(remote.items()):
        local = files[name]
        digest = expected = sha256(local)
        if channel == "npm":
            expected = "sha512-" + base64.b64encode(hashlib.sha512(local).digest()).decode("ascii")
        require(checksum == expected, f"{name}: conflict with published checksum")
        location = urlsplit(url)
        require(location.scheme == "https" and location.netloc == host, f"{name}: unexpected download URL")
        require(get(url, limit=len(local), token=token) == local, f"{name}: conflict with downloaded bytes")
        print(f"{name}: verified registry checksum and downloaded bytes (SHA-256 {digest})", file=sys.stderr)
    return sorted(files.keys() - remote.keys())


def ship_github(directory, version, name, data, token):
    files = {name: data}
    if not readback("npm", version, files, token):
        return
    try:
        with tarfile.open(fileobj=io.BytesIO(data), mode="r:gz") as archive:
            member = archive.getmember("package/package.json")
            require(member.isfile() and member.size <= 1024 * 1024, "invalid archived npm manifest")
            with archive.extractfile(member) as manifest:
                package = json.load(manifest)
    except tarfile.TarError as error:
        raise ValueError(f"{name}: invalid signed npm archive") from error
    require(package["name"] == NPM and package["version"] == version
            and package.get("publishConfig", {}).keys() <= {"access"},
            "unexpected archived npm package identity or configuration")
    path = directory / name
    path.write_bytes(data)
    config = directory / ".npmrc"
    config.write_text("//npm.pkg.github.com/:_authToken=${NODE_AUTH_TOKEN}\n", encoding="ascii")
    error = None
    registry = f"https://{GITHUB_NPM}/"
    try:
        subprocess.run(
            ["npm", "publish", f"./{name}", "--ignore-scripts", "--fetch-retries=0",
             f"--registry={registry}", f"--@meritt:registry={registry}"],
            cwd=directory, env={**os.environ, "NPM_CONFIG_USERCONFIG": str(config), "NODE_AUTH_TOKEN": token},
            check=True, timeout=45,
        )
    except subprocess.SubprocessError as failure:
        error = failure

    for delay in (0, 2, 4, 8):
        if delay:
            sleep(delay)
        try:
            if not readback("npm", version, files, token):
                return
        except URLError as failure:
            if isinstance(failure, HTTPError) and failure.code not in {404, 429, 500, 502, 503, 504}:
                raise
            if error is None:
                error = failure
    raise ValueError(f"{name} is not visible in GitHub Packages. Rerun the failed shipment job.") from error


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("action", choices=("preflight", "readback"))
    parser.add_argument("channel", choices=CHANNELS)
    parser.add_argument("release_dir", type=Path)
    parser.add_argument("version")
    parser.add_argument("manifest_sha256")
    parser.add_argument("--snapshot", type=Path)
    args = parser.parse_args()
    try:
        snapshot = args.snapshot
        if args.action == "preflight":
            require(snapshot is not None and not snapshot.is_symlink() and snapshot.is_dir()
                    and snapshot.stat().st_mode & 0o077 == 0 and not any(snapshot.iterdir()),
                    "preflight requires an empty private snapshot directory")
        else:
            require(snapshot is None, "--snapshot is only used during preflight")
        manifest, files = release_files(
            args.release_dir, args.version, args.channel, args.manifest_sha256, preflight=args.action == "preflight",
        )
        missing = readback(args.channel, args.version, files)
        if args.action == "readback":
            require(not missing, f"missing from registry: {', '.join(missing)}")
        elif missing:
            (snapshot / MANIFEST).write_bytes(manifest)
            for name, data in files.items():
                (snapshot / name).write_bytes(data)
            if args.channel == "crate":
                (snapshot / "crate-request").write_bytes(crate_body(files[missing[0]], args.version))
            print("\n".join(missing))
    except (OSError, ValueError, KeyError, TypeError, tarfile.TarError, subprocess.CalledProcessError) as error:
        parser.exit(1, f"{parser.prog}: {error}\n")


if __name__ == "__main__":
    main()
