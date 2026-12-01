import json
import os
import re
import subprocess
import sys
from base64 import b64decode
from concurrent.futures import ThreadPoolExecutor
from io import BytesIO
from pathlib import Path
from time import sleep
from urllib.parse import urlencode
from zipfile import BadZipFile, ZipFile

sys.path.insert(0, str(Path(__file__).resolve().parents[2] / "xtask"))
from release import (CRATE, MANIFEST, MAX_ARCHIVE, SUMS, candidate, checkout_head, decode, digest, positive, release_names,
                     require, sha256, verify_release)
from publish import ship_github

REPOSITORY = "meritt/gsx.rs"
WORKFLOW = ".github/workflows/release.yml"
AUTHORITY = ".github/workflows/ci.yml"
MAIN = "refs/heads/main"
PREDICATE = "https://github.com/meritt/gsx.rs/attestations/release-set/v1"
BUNDLE = "release-manifest.sigstore.json"
SIGNATURE = "release-signature"
TAG = r"v(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)"
MAX_METADATA = 1024 * 1024


class GitHubError(ValueError):
    pass


class Missing(GitHubError):
    pass


def encode(value):
    return json.dumps(value, separators=(",", ":"), sort_keys=True)


def gh(*args):
    result = subprocess.run(["gh", *args], capture_output=True, timeout=20)
    if result.returncode:
        message = result.stderr.decode(errors="replace").strip()
        if message.endswith("(HTTP 404)") or message.endswith("(HTTP 410)"):
            raise Missing(message)
        raise GitHubError(message or f"gh exited {result.returncode}")
    return result.stdout


def api(repo, path):
    return decode(gh("api", f"repos/{repo}/{path}"))


def output(**values):
    with open(os.environ["GITHUB_OUTPUT"], "a", encoding="utf-8") as file:
        for key, value in values.items():
            print(f"{key}={value}", file=file)


def commit(value):
    return isinstance(value, str) and re.fullmatch(r"[0-9a-f]{40}", value) and value != "0" * 40


def live_tag(repo, ref, source=None):
    require(re.fullmatch(TAG, ref), "expected a canonical release tag")
    tag_ref = api(repo, f"git/ref/tags/{ref}")
    require(tag_ref["ref"] == f"refs/tags/{ref}", "unexpected tag ref")
    obj = tag_ref["object"]
    require(obj["type"] == "tag" and commit(obj["sha"]), "release requires an annotated tag")
    tag = api(repo, f"git/tags/{obj['sha']}")
    require(tag["sha"] == obj["sha"] and tag["tag"] == ref, "annotated tag identity differs")
    target = tag["object"]
    require(target["type"] == "commit" and commit(target["sha"]) and source in {None, target["sha"]},
            "annotated tag must directly target the reviewed commit")
    return {"ref": f"refs/tags/{ref}", "object": obj["sha"], "source": target["sha"]}


def reviewed_source(repo, source):
    history = api(repo, f"compare/{source}...main?per_page=1")
    require(history["status"] in {"ahead", "identical"} and history["merge_base_commit"]["sha"] == source,
            "candidate is outside reviewed main history")


def event_tag(event, tag):
    require(event["ref"] == tag["ref"] and event["created"] is True
            and event["deleted"] is False and event["forced"] is False
            and event["after"] in {tag["source"], tag["object"]}, "push does not identify the new release tag")


def context():
    repo = os.environ["GITHUB_REPOSITORY"]
    repo_id = int(os.environ["GITHUB_REPOSITORY_ID"])
    source = os.environ["GITHUB_SHA"]
    require(repo == REPOSITORY and commit(source) and positive(repo_id), "invalid workflow source or repository")
    return repo, repo_id, source


def archive_metadata(artifact, expected, name, maximum):
    run = artifact["workflow_run"]
    require(artifact["expired"] is False and artifact["name"] == name
            and positive(artifact["id"]) and positive(artifact["size_in_bytes"])
            and artifact["size_in_bytes"] <= maximum
            and artifact["digest"].startswith("sha256:") and digest(artifact["digest"][7:])
            and run["id"] == expected["run_id"] and run["head_sha"] == expected["source"]
            and run["repository_id"] == run["head_repository_id"] == expected["repository_id"],
            f"artifact metadata differs for {name}")


def unpack_archive(data, artifact, names, directory, maximum):
    require(len(data) == artifact["size_in_bytes"] and f"sha256:{sha256(data)}" == artifact["digest"],
            "raw artifact size or SHA-256 differs")
    with ZipFile(BytesIO(data)) as archive:
        entries = archive.infolist()
        require(len(entries) == len(names) and {entry.filename for entry in entries} == set(names)
                and sum(entry.file_size for entry in entries) <= maximum,
                "artifact members differ from the expected flat set")
        directory.mkdir()
        for entry in entries:
            (directory / entry.filename).write_bytes(archive.read(entry))


def download_archive(repo, artifact, names, directory, maximum):
    data = gh("api", f"repos/{repo}/actions/artifacts/{artifact['id']}/zip")
    unpack_archive(data, artifact, names, directory, maximum)


def payload(repo, identity, version, directory):
    artifact_id = identity["artifact_id"]
    require(positive(artifact_id) and digest(identity["artifact_digest"]), "invalid release-set artifact identity")
    metadata = api(repo, f"actions/artifacts/{artifact_id}")
    if metadata["expired"]:
        raise Missing("original release-set artifact expired")
    match = re.fullmatch(r"release-set-([1-9][0-9]*)", metadata["name"])
    require(match is not None, "unexpected release-set artifact name")
    archive_metadata(metadata, identity, match[0], MAX_ARCHIVE)
    require(metadata["id"] == artifact_id and metadata["digest"] == f"sha256:{identity['artifact_digest']}",
            "release-set artifact ID or digest differs")
    download_archive(repo, metadata, [MANIFEST, SUMS, *release_names(version).values()], directory, MAX_ARCHIVE)
    return int(match[1])


def check_manifest(directory, version, identity, manifest_sha256):
    manifest = verify_release(directory, version, manifest_sha256)
    require(all(manifest[key] == identity[key] for key in ("source", "repository_id", "run_id", "run_attempt")),
            "manifest repository, source, run or attempt differs")


def verify_bundle_subject(repo, repo_id, source, version, tag, directory, bundle):
    require(repo == REPOSITORY and positive(repo_id) and commit(source), "invalid expected release authority or source")
    require(tag["source"] == source and tag["ref"] == f"refs/tags/v{version}" and commit(tag["object"]),
            "recorded annotated tag differs from release identity")
    manifest_path = directory / MANIFEST
    require(bundle.stat().st_size <= MAX_METADATA and manifest_path.stat().st_size <= MAX_METADATA,
            "manifest or attestation bundle exceeds the size limit")
    verified = decode(gh("attestation", "verify", str(manifest_path), "--bundle", str(bundle), "--repo", repo,
                         "--source-digest", source, "--signer-workflow", f"{repo}/{AUTHORITY}",
                         "--predicate-type", PREDICATE,
                         "--deny-self-hosted-runners", "--format", "json"))
    require(len(verified) == 1, "expected one verified release attestation")
    result = verified[0]["verificationResult"]
    statement = result["statement"]
    selection = statement["predicate"]
    candidate(selection)
    require(selection["source"] == source and selection["repository_id"] == repo_id
            and selection["version"] == version and commit(selection["definition"])
            and positive(selection["artifact_id"]) and digest(selection["artifact_digest"]),
            "attestation selection differs from the authorized release")
    require(selection["tag"] == tag, "attestation records a different annotated tag")
    ref = tag["ref"]
    cert = result["signature"]["certificate"]
    origin = f"https://github.com/{repo}"
    signer_attempt = selection["signer_attempt"]
    require(positive(signer_attempt) and signer_attempt >= selection["run_attempt"], "invalid signer invocation")
    invocation = f"{origin}/actions/runs/{selection['run_id']}/attempts/{signer_attempt}"
    require(cert["sourceRepositoryRef"] == ref and cert["sourceRepositoryIdentifier"] == str(repo_id)
            and cert["sourceRepositoryDigest"] == source
            and cert["buildConfigURI"] == f"{origin}/{WORKFLOW}@{ref}" and cert["buildConfigDigest"] == source
            and cert["buildSignerURI"] == f"{origin}/{AUTHORITY}@{MAIN}"
            and cert["buildSignerDigest"] == selection["definition"] and cert["runInvocationURI"] == invocation
            and cert["runnerEnvironment"] == "github-hosted"
            and cert["buildTrigger"] == "push",
            "attestation certificate source, protected signer or invocation differs")
    reviewed_source(repo, selection["definition"])
    manifest_sha256 = sha256(manifest_path.read_bytes())
    require(statement["subject"] == [{"name": MANIFEST, "digest": {"sha256": manifest_sha256}}],
            "attestation subject differs from the canonical manifest")
    return {**selection, "manifest_sha256": manifest_sha256}

def signed_candidate(repo, repo_id, source, version, tag, directory, draft_bundle=None):
    identity = {
        "repository_id": repo_id, "source": source, "run_id": int(os.environ["GITHUB_RUN_ID"]),
    }
    signature = directory / "signature"
    release = directory / "release"
    if draft_bundle is not None and draft_bundle["state"] == "uploaded":
        signature.mkdir()
        (signature / BUNDLE).write_bytes(download_asset(repo, draft_bundle))
    else:
        artifact_id = int(os.environ["SIGNATURE_ID"] or 0)
        require(positive(artifact_id), "the original run's signature is unavailable")
        try:
            artifact = api(repo, f"actions/artifacts/{artifact_id}")
            require(not artifact["expired"], "the original run's signature artifact expired")
            archive_metadata(artifact, identity, SIGNATURE, MAX_METADATA)
            require(artifact["id"] == artifact_id, "signature artifact ID differs")
            download_archive(repo, artifact, [BUNDLE], signature, MAX_METADATA)
        except Missing as error:
            raise ValueError(f"the original run's signature is unavailable: {error}") from error
    bundle = signature / BUNDLE
    envelope = decode(bundle.read_bytes())["dsseEnvelope"]
    claim = decode(b64decode(envelope["payload"], validate=True))["predicate"]
    identity.update(artifact_id=claim["artifact_id"], artifact_digest=claim["artifact_digest"])
    try:
        identity["run_attempt"] = payload(repo, identity, version, release)
    except Missing as error:
        raise ValueError(f"the original run's release archives are unavailable: {error}") from error
    selection = verify_bundle_subject(repo, repo_id, source, version, tag, release, bundle)
    same_run(selection)
    require(all(selection[key] == value for key, value in identity.items()), "signature covers a different build")
    check_manifest(release, version, selection, selection["manifest_sha256"])
    return selection


def same_run(selection):
    require(selection["run_id"] == int(os.environ["GITHUB_RUN_ID"])
            and selection["signer_attempt"] <= int(os.environ["GITHUB_RUN_ATTEMPT"]),
            "signature was created outside this run or by a later attempt")


def public_release(repo, ref):
    try:
        release = api(repo, f"releases/tags/{ref}")
    except Missing:
        return None
    require(release["tag_name"] == ref and release["draft"] is False and positive(release["id"]),
            "invalid published release identity")
    return release


def existing_release(repo, ref):
    try:
        release = decode(gh("release", "view", ref, "--repo", repo, "--json",
                            "databaseId,tagName,isDraft,isImmutable,isPrerelease,targetCommitish"))
    except GitHubError as error:
        if str(error) == "release not found":
            return None
        raise
    require(positive(release["databaseId"]) and release["tagName"] == ref and type(release["isDraft"]) is bool,
            "invalid discovered release identity")
    return {"id": release["databaseId"], "tag_name": release["tagName"], "draft": release["isDraft"],
            "immutable": release["isImmutable"], "prerelease": release["isPrerelease"],
            "target_commitish": release["targetCommitish"]}


def checked_version(directory):
    import tomllib

    version = tomllib.loads((directory / "Cargo.toml").read_text())["workspace"]["package"]["version"]
    npm = decode((directory / "packages/npm/package.json").read_bytes())["version"]
    python = tomllib.loads((directory / "packages/python/pyproject.toml").read_text())["project"]["version"]
    require(re.fullmatch(TAG, f"v{version}") and npm == python == version, "release package versions differ")
    for lock in ("Cargo.lock", "fuzz/Cargo.lock"):
        packages = tomllib.loads((directory / lock).read_text())["package"]
        require([row["version"] for row in packages if row["name"] == CRATE] == [version],
                f"{lock}: gsx-core version differs")
    return version


def retry_state(repo, source, ref):
    if int(os.environ["GITHUB_RUN_ATTEMPT"]) == 1:
        return False, ""
    if public_release(repo, ref) is not None:
        return True, ""
    run_id = int(os.environ["GITHUB_RUN_ID"])
    run = f"actions/runs/{run_id}"
    artifacts = api(repo, f"{run}/artifacts?name={SIGNATURE}")["artifacts"]
    require(len(artifacts) <= 1, "multiple signatures in this release run")
    if artifacts:
        signature_id = artifacts[0]["id"]
        require(positive(signature_id), "invalid same-run signature artifact ID")
        return True, signature_id
    pages = decode(gh("api", "--paginate", "--slurp", f"repos/{repo}/{run}/jobs?filter=all&per_page=100"))
    signed = any(job["name"].rsplit(" / ", 1)[-1] == "Sign" and job["run_id"] == run_id
                 and job["head_sha"] == source and job["status"] == "completed" and job["conclusion"] == "success"
                 for page in pages for job in page["jobs"])
    return signed, ""


def authorize(source_directory):
    repo, _, source = context()
    event, ref = os.environ["GITHUB_EVENT_NAME"], os.environ["GITHUB_REF"]
    definition = os.environ["DEFINITION"]
    require(os.environ["GITHUB_WORKFLOW_SHA"] == source and os.environ["GITHUB_WORKFLOW_REF"] == f"{repo}/{WORKFLOW}@{ref}"
            and commit(definition) and checkout_head(".") == definition and checkout_head(source_directory) == source,
            "caller, authority or source checkout differs")
    version = checked_version(source_directory)
    reviewed_source(repo, source)
    require(event == "push" and ref == f"refs/tags/v{version}", "release tag differs from package version")
    tag = live_tag(repo, f"v{version}", source)
    payload = decode(Path(os.environ["GITHUB_EVENT_PATH"]).read_bytes())
    event_tag(payload, tag)
    print(f"Observed {tag['ref']} object {tag['object']} at commit {source} with push after {payload['after']}")
    resume, signature_id = retry_state(repo, source, f"v{version}")
    output(version=version, tag=encode(tag), resume=str(resume).lower(), signature_id=signature_id)


def prepare_signature(temp):
    repo, repo_id, source, version, tag = release_context()
    definition, job = os.environ["DEFINITION"], decode(os.environ["JOB_CONTEXT"])
    require(job["workflow_ref"] == f"{repo}/{AUTHORITY}@{MAIN}" and job["workflow_sha"] == definition
            and checkout_head(".") == definition, "signer is outside the protected definition")
    ref = f"refs/tags/v{version}"
    require(os.environ["GITHUB_EVENT_NAME"] == "push" and os.environ["GITHUB_REF"] == ref
            and os.environ["GITHUB_WORKFLOW_SHA"] == source
            and os.environ["GITHUB_WORKFLOW_REF"] == f"{repo}/{WORKFLOW}@{ref}",
            "signing requires the reviewed tag workflow")
    reviewed_source(repo, source)
    require(live_tag(repo, f"v{version}", source) == tag, "release tag changed before signing")
    event_tag(decode(Path(os.environ["GITHUB_EVENT_PATH"]).read_bytes()), tag)
    run_id, attempt = int(os.environ["GITHUB_RUN_ID"]), int(os.environ["GITHUB_RUN_ATTEMPT"])
    identity = {
        "repository_id": repo_id, "source": source, "run_id": run_id,
        "artifact_id": int(os.environ["SET_ID"]), "artifact_digest": os.environ["SET_DIGEST"],
    }
    directory = temp / "release"
    builder_attempt = payload(repo, identity, version, directory)
    require(builder_attempt <= attempt, "release set was assembled by a later attempt")
    identity["run_attempt"] = builder_attempt
    check_manifest(directory, version, identity, sha256((directory / MANIFEST).read_bytes()))
    predicate = dict(identity, definition=definition, version=version, tag=tag, signer_attempt=attempt)
    (temp / "predicate.json").write_text(encode(predicate) + "\n", encoding="utf-8")


def release_by_id(repo, release_id, ref):
    require(positive(release_id), "invalid selected release ID")
    release = api(repo, f"releases/{release_id}")
    require(release["id"] == release_id and release["tag_name"] == ref and type(release["draft"]) is bool,
            "release ID or tag changed since selection")
    return release


def release_context():
    repo, repo_id, source = context()
    version = os.environ["VERSION"]
    tag = decode(os.environ["TAG_IDENTITY"])
    return repo, repo_id, source, version, tag


def retry_read(read):
    for delay in (0, 2, 4, 8):
        if delay:
            sleep(delay)
        result = read()
        if result is not None:
            return result
    return None


def release_names_in_order(version):
    return (MANIFEST, BUNDLE, SUMS, *release_names(version).values())


def release_asset_path(directory, name):
    return directory / ("signature" if name == BUNDLE else "release") / name


def starter(asset):
    return (asset["state"] == "starter" and type(asset["size"]) is int and asset["size"] == 0
            and asset.get("digest") in (None, "", f"sha256:{sha256(b'')}"))


def release_assets(repo, release_id, version):
    rows = api(repo, f"releases/{release_id}/assets?per_page=100")
    assets = {row["name"]: row for row in rows}
    ids = {row["id"] for row in rows}
    require(len(rows) == len(assets) == len(ids) and assets.keys() <= set(release_names_in_order(version)),
            "release has duplicate or unexpected assets")
    for name, asset in assets.items():
        ceiling = MAX_METADATA if name in {MANIFEST, SUMS, BUNDLE} else MAX_ARCHIVE
        require(positive(asset["id"]) and
                (starter(asset) or asset["state"] == "uploaded" and positive(asset["size"]) and asset["size"] <= ceiling),
                f"unexpected release asset state or size: {name}")
    require(sum(row["size"] for row in rows) <= MAX_ARCHIVE + MAX_METADATA, "release assets exceed the size limit")
    return assets


def download_asset(repo, asset):
    def fetch():
        try:
            return gh("api", "-H", "Accept: application/octet-stream", f"repos/{repo}/releases/assets/{asset['id']}")
        except Missing:
            return None

    data = retry_read(fetch)
    require(data is not None, f"release asset is unavailable: {asset['name']}")
    require(len(data) == asset["size"] and asset.get("digest") in (None, "", f"sha256:{sha256(data)}"),
            f"release size or SHA-256 differs for {asset['name']}")
    return data


def complete(assets, version):
    return assets.keys() == set(release_names_in_order(version)) and all(a["state"] == "uploaded" for a in assets.values())


def verify_downloaded(repo, repo_id, source, version, tag, assets, directory):
    require(complete(assets, version), "release is missing the complete signed set")
    (directory / "release").mkdir()
    (directory / "signature").mkdir()

    def fetch(asset):
        path = release_asset_path(directory, asset["name"])
        data = download_asset(repo, asset)
        path.write_bytes(data)
        return asset["name"], sha256(data)

    with ThreadPoolExecutor(max_workers=4) as pool:
        digests = dict(pool.map(fetch, assets.values()))
    bundle = release_asset_path(directory, BUNDLE)
    selection = verify_bundle_subject(repo, repo_id, source, version, tag, directory / "release", bundle)
    check_manifest(directory / "release", version, selection, selection["manifest_sha256"])
    return selection, digests


def release_request(repo, path, method, **fields):
    form = []
    for key, value in fields.items():
        if type(value) is bool:
            form.extend(("-F", f"{key}={str(value).lower()}"))
        else:
            form.extend(("-f", f"{key}={value}"))
    return decode(gh("api", "--method", method, f"repos/{repo}/{path}", *form))


def check_draft(release, ref, source):
    require(positive(release["id"]) and release["tag_name"] == ref and release["draft"] is True
            and release["immutable"] is False and release["target_commitish"] == source
            and release["prerelease"] is False, "draft ID, tag, target or state conflicts with the release")


def create_draft(repo, ref, source):
    try:
        release = release_request(repo, "releases", "POST", tag_name=ref, target_commitish=source,
                                  name=ref, draft=True)
    except (GitHubError, subprocess.TimeoutExpired) as error:
        release = retry_read(lambda: existing_release(repo, ref))
        if release is None:
            raise ValueError(f"draft creation did not produce a visible release for {ref}: {error}") from error
    else:
        check_draft(release, ref, source)
    return release


def draft_assets(repo, release_id, version):
    try:
        return release_assets(repo, release_id, version)
    except Missing:
        return None


def upload_asset(repo, release_id, version, path, data):
    name = path.name
    endpoint = f"https://uploads.github.com/repos/{repo}/releases/{release_id}/assets?{urlencode({'name': name})}"
    try:
        row = decode(gh("api", "--method", "POST", "-H", "Content-Type: application/octet-stream",
                        "-H", f"Content-Length: {len(data)}", "--input", str(path), endpoint))
    except (GitHubError, subprocess.TimeoutExpired) as error:
        def uploaded():
            rows = draft_assets(repo, release_id, version)
            asset = rows.get(name) if rows is not None else None
            return asset if asset and asset["state"] == "uploaded" else None

        row = retry_read(uploaded)
        if row is None:
            raise ValueError(f"upload of {name} did not complete: {error}. Rerun the failed job.") from error
    require(row["name"] == name and positive(row["id"]) and row["state"] == "uploaded" and row["size"] == len(data)
            and row.get("digest") in (None, "", f"sha256:{sha256(data)}"),
            f"uploaded asset conflicts with the signed set: {name}")


def remove_starter(repo, release_id, version, tag, asset):
    ref, source = tag["ref"].removeprefix("refs/tags/"), tag["source"]
    check_draft(release_by_id(repo, release_id, ref), ref, source)
    current = release_assets(repo, release_id, version).get(asset["name"])
    require(current is not None and current["id"] == asset["id"] and starter(current),
            f"draft asset changed before recovery: {asset['name']}")
    require(live_tag(repo, ref, source) == tag, "release tag changed before starter recovery")
    endpoint = f"repos/{repo}/releases/assets/{asset['id']}"
    try:
        gh("api", "--method", "DELETE", endpoint)
    except (GitHubError, subprocess.TimeoutExpired) as error:
        if asset["name"] in release_assets(repo, release_id, version):
            raise ValueError(f"empty starter {asset['name']} could not be recovered: {error}") from error


def match_draft_assets(repo, assets, staged):
    def check(asset):
        name = asset["name"]
        require(download_asset(repo, asset) == release_asset_path(staged, name).read_bytes(),
                f"draft asset conflicts with the signed set: {name}")

    with ThreadPoolExecutor(max_workers=4) as pool:
        for _ in pool.map(check, (asset for asset in assets.values() if asset["state"] == "uploaded")):
            pass


def publish(temp):
    repo, repo_id, source, version, tag = release_context()
    ref = f"v{version}"
    require(live_tag(repo, ref, source) == tag, "release tag changed before delivery")
    release = existing_release(repo, ref)
    if release is not None and not release["draft"]:
        output(release_id=release["id"])
        return
    if release is not None:
        check_draft(release, ref, source)
    assets = {} if release is None else retry_read(lambda: draft_assets(repo, release["id"], version))
    require(assets is not None, f"draft {release['id'] if release else ref} assets are unavailable. Rerun the failed job.")
    missing = [name for name in release_names_in_order(version)
               if name not in assets or assets[name]["state"] != "uploaded"]
    staged = temp / "candidate"
    staged.mkdir()
    try:
        signed_candidate(repo, repo_id, source, version, tag, staged, assets.get(BUNDLE))
    except ValueError as error:
        detail = f" (missing: {', '.join(missing)})" if missing else ""
        raise ValueError(f"cannot verify the original set for {ref}{detail}: {error}") from error
    if release is None:
        require(live_tag(repo, ref, source) == tag, "release tag changed before draft creation")
        release = create_draft(repo, ref, source)
        if not release["draft"]:
            output(release_id=release["id"])
            return
        assets = retry_read(lambda: draft_assets(repo, release["id"], version))
        require(assets is not None, f"draft {release['id']} assets are unavailable. Rerun the failed job.")
        missing = [name for name in missing if name not in assets or assets[name]["state"] != "uploaded"]
    release_id = release["id"]
    if missing:
        match_draft_assets(repo, assets, staged)
        check_draft(release_by_id(repo, release_id, ref), ref, source)
        require(live_tag(repo, ref, source) == tag, "release tag changed before draft upload")
        for name in missing:
            if name in assets:
                remove_starter(repo, release_id, version, tag, assets[name])
            path = release_asset_path(staged, name)
            upload_asset(repo, release_id, version, path, path.read_bytes())

        def complete_assets():
            rows = draft_assets(repo, release_id, version)
            return rows if rows is not None and complete(rows, version) else None

        assets = retry_read(complete_assets)
        require(assets is not None, f"draft {release_id} assets are incomplete. Rerun the failed job.")
    match_draft_assets(repo, assets, staged)

    current = release_by_id(repo, release_id, ref)
    if current["draft"]:
        check_draft(current, ref, source)
        latest = release_assets(repo, release_id, version)
        fields = ("id", "name", "state", "size", "digest")
        require({name: tuple(row.get(key) for key in fields) for name, row in latest.items()} ==
                {name: tuple(row.get(key) for key in fields) for name, row in assets.items()},
                "draft assets changed after readback")
        require(live_tag(repo, ref, source) == tag, "release tag changed before finalization")
        try:
            current = release_request(repo, f"releases/{release_id}", "PATCH", draft=False)
        except (GitHubError, subprocess.TimeoutExpired) as error:
            def published():
                try:
                    release = release_by_id(repo, release_id, ref)
                except Missing:
                    return None
                return release if release["draft"] is False else None

            current = retry_read(published)
            if current is None:
                raise ValueError(f"draft {release_id} was not finalized: {error}. Rerun the failed job.") from error
    require(current["id"] == release_id and current["tag_name"] == ref and current["draft"] is False,
            "published release response differs from the verified draft")
    output(release_id=release_id)


def platform_statement(repo, ref):
    try:
        return decode(gh("release", "verify", ref, "--repo", repo, "--format", "json"))["verificationResult"]["statement"]
    except GitHubError as error:
        if str(error).startswith(("no attestations for tag ", "no attestations found for release ")):
            return None
        raise


def verify_public(repo, repo_id, source, version, tag, directory, release_id=None):
    ref = f"v{version}"
    require(live_tag(repo, ref, source) == tag, "release tag changed before public verification")

    def immutable_release():
        release = public_release(repo, ref)
        if release is None:
            return None
        require(release_id is None or release["id"] == release_id, "public release ID differs from the selected release")
        return release if release["immutable"] is True else None

    release = retry_read(immutable_release)
    require(release is not None, f"public immutable release {ref} is unavailable. Rerun verification.")
    published_id = release["id"]
    statement = retry_read(lambda: platform_statement(repo, ref))
    require(statement is not None, f"GitHub release attestation for {ref} is unavailable. Rerun verification.")
    predicate = statement["predicate"]
    require(predicate.get("databaseId") == str(published_id) and predicate.get("tag") == ref
            and predicate.get("repository") == repo
            and predicate.get("packageId") == predicate.get("repositoryId") == str(repo_id),
            "GitHub attestation covers a different release")
    assets = release_assets(repo, published_id, version)
    selection, digests = verify_downloaded(repo, repo_id, source, version, tag, assets, directory)
    if release_id is not None:
        same_run(selection)
    subjects = statement["subject"]
    named = {subject["name"]: subject["digest"]["sha256"] for subject in subjects if subject.get("name")}
    refs = [subject["digest"] for subject in subjects if not subject.get("name")]
    require(len(subjects) == len(digests) + 1 and refs == [{"sha1": tag["object"]}] and named == digests,
            "GitHub attestation covers different tag or asset bytes")
    npm = release_names(version)["npm"]
    return selection["manifest_sha256"], {"id": assets[npm]["id"], "name": npm,
                                           "size": assets[npm]["size"], "digest": f"sha256:{digests[npm]}"}


def readback(temp):
    repo, repo_id, source, version, tag = release_context()
    manifest, asset = verify_public(repo, repo_id, source, version, tag, temp, int(os.environ["RELEASE_ID"]))
    print(f"Verified immutable release v{version}, signed manifest SHA-256 {manifest}")
    output(npm_asset=encode(asset))


def ship(temp):
    repo, _, _ = context()
    version = os.environ["VERSION"]
    asset = decode(os.environ["NPM_ASSET"])
    require(asset["name"] == release_names(version)["npm"] and positive(asset["id"])
            and positive(asset["size"]) and asset["size"] <= MAX_ARCHIVE
            and re.fullmatch(r"sha256:[0-9a-f]{64}", asset["digest"]), "invalid verified npm asset identity")
    ship_github(temp, version, asset["name"], download_asset(repo, asset), os.environ["GH_TOKEN"])


def main():
    mode, *args = sys.argv[1:]
    if mode == "authorize":
        source_directory, = map(Path, args)
        authorize(source_directory)
    elif mode == "verify-public":
        version, directory = args
        repo = REPOSITORY
        repo_id = decode(gh("api", f"repos/{repo}"))["id"]
        tag = live_tag(repo, f"v{version}")
        reviewed_source(repo, tag["source"])
        manifest, _ = verify_public(repo, repo_id, tag["source"], version, tag, Path(directory))
        print(manifest)
    else:
        directory, = args
        actions = {"prepare-signature": prepare_signature, "publish": publish, "readback": readback, "ship": ship}
        actions[mode](Path(directory))


if __name__ == "__main__":
    try:
        main()
    except (BadZipFile, KeyError, OSError, TypeError, ValueError, subprocess.SubprocessError) as error:
        sys.exit(str(error))
