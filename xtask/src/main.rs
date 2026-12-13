mod corpus;

use std::collections::BTreeMap;
use std::fmt::Display;
use std::fs::File;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::{env, fs};

use gsx_core::document;
use gsx_core::project::FACT_MAX_ITEMS;
use serde_json::{Value, json};

const USAGE: &str = "usage: cargo xtask header [--check] | wasm | xcframework | wheel | replay [npm|node|swift|python]... \
                     | package <crate|npm|swift|python> <dir> [--replay] | pin [--check] [<swift-zip-or-dir>] \
                     | corpus | bench [--wasm] [--out <file>]";

const RELEASES: &str = "https://github.com/meritt/gsx.rs/releases/download";

const BINARYEN: &str = "134";

const WASM_OPT_FLAGS: [&str; 8] = [
    "-Os",
    "--one-caller-inline-max-function-size=120",
    "--converge",
    "--reorder-functions-by-name",
    "--low-memory-unused",
    "--strip-debug",
    "--strip-producers",
    "--strip-target-features",
];

const WASM_GZIP_BUDGET: u64 = 376_000;

const GLUE_MARKER: &str = "/* @glue */";

const MACOS: &str = "27.0";

const MACOS_WHEEL: &str = "11.0";

const SOURCE_DATE_EPOCH: &str = "315532800";

const APPLE_TARGETS: [&str; 2] = ["aarch64-apple-darwin", "x86_64-apple-darwin"];

const CORPUS: [&str; 2] = ["testdata/corpus/document.jsonl", "testdata/corpus/diagnostics.jsonl"];
const EDITOR_PREFIXES: &[&str] = &[
    "Meet at ::time[launch]{datetime=\"2026-11-",
    "- Foo\n- * *",
    "A\n\n::media{ids=\"p,cover\" layout=\"collage\"}",
    "==outer ++under ||секрет 😀||",
];
const SELECTION: &str = "testdata/corpus/targets/x-plain.jsonl";

type Result<T = ()> = std::result::Result<T, String>;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["header"] => lock_product("swift").and_then(|_lock| header(false)),
        ["header", "--check"] => header(true),
        ["wasm"] => lock_product("npm").and_then(|_lock| report_wasm_size(&wasm()?).map(drop)),
        ["xcframework"] => xcframework(),
        ["wheel"] => wheel(),
        ["replay", bindings @ ..] => replay(bindings),
        ["package", product, out] => package(product, Path::new(out), false),
        ["package", product, out, "--replay"] => package(product, Path::new(out), true),
        ["pin"] => pin(false, None),
        ["pin", "--check"] => pin(true, None),
        ["pin", "--check", dir] => pin(true, Some(Path::new(dir))),
        ["pin", dir] => pin(false, Some(Path::new(dir))),
        ["corpus"] => regenerate(),
        ["bench"] => bench(None, false),
        ["bench", "--wasm"] => bench(None, true),
        ["bench", "--out", out] => bench(Some(out), false),
        ["bench", "--wasm", "--out", out] => bench(Some(out), true),
        _ => Err(USAGE.to_owned()),
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("xtask: {error}");
            ExitCode::FAILURE
        }
    }
}

fn header(check: bool) -> Result {
    let ffi = root().join("crates/gsx-ffi");
    let path = ffi.join("include/gsx.h");
    let mut config = cbindgen::Config::from_file(ffi.join("cbindgen.toml"))?;
    config.after_includes = Some(format!("\n#define GSX_MEDIA_ID_PATTERN {:?}", document::MEDIA_ID_PATTERN));
    let bindings = cbindgen::Builder::new()
        .with_crate(&ffi)
        .with_config(config)
        .generate()
        .map_err(|e| format!("cbindgen: {e}"))?;
    if check {
        let mut fresh = Vec::new();
        bindings.write(&mut fresh);
        if fs::read(&path).map_err(at(path.display()))? != fresh {
            return Err(format!("{} is stale: run `cargo xtask header`", path.display()));
        }
    } else {
        bindings.write_to_file(&path);
    }
    Ok(())
}

fn wasm() -> Result<PathBuf> {
    let dist = root().join("packages/npm/dist");
    stage_wasm(&dist, &root().join("target/staging/bindgen"))?;
    Ok(dist)
}

fn stage_wasm(dist: &Path, bindgen_out: &Path) -> Result {
    let root = root();
    let (version, target_dir) = workspace()?;
    let manifest = root.join("packages/npm/package.json");
    let npm: Value = read_json(&manifest)?;
    if npm["version"] != version.as_str() {
        return Err(format!("{} has version {}, Cargo.toml {version}", manifest.display(), npm["version"]));
    }

    let bindgen = tool("WASM_BINDGEN", Some(root.join("target/tools/bin/wasm-bindgen")), "wasm-bindgen");
    let expected = locked_version("wasm-bindgen")?;
    let found = capture(Command::new(&bindgen).arg("--version"))?;
    if found != format!("wasm-bindgen {expected}") {
        return Err(format!(
            "{} is {found}, Cargo.lock has wasm-bindgen {expected}: \
             cargo install wasm-bindgen-cli --version ={expected} --locked --root target/tools",
            bindgen.display()
        ));
    }
    let opt = tool("WASM_OPT", None, "wasm-opt");
    let found = capture(Command::new(&opt).arg("--version"))?;
    let banner = found.strip_suffix(')').and_then(|s| s.split_once(" (")).map_or(found.as_str(), |(name, _)| name);
    if banner != format!("wasm-opt version {BINARYEN}") {
        return Err(format!("{} is {found}, the package is built with binaryen {BINARYEN}", opt.display()));
    }

    run(release_cargo()?.args([
        "build",
        "-p",
        "gsx-wasm",
        "--profile",
        "wasm",
        "--locked",
        "--target",
        "wasm32-unknown-unknown",
    ]))?;
    let module = target_dir.join("wasm32-unknown-unknown/wasm/gsx_wasm.wasm");
    fresh_dir(bindgen_out)?;
    run(Command::new(&bindgen)
        .args(["--target", "no-modules", "--no-typescript", "--out-dir"])
        .arg(bindgen_out)
        .arg(&module))?;

    fresh_dir(dist)?;
    run(Command::new(&opt)
        .args(WASM_OPT_FLAGS)
        .arg(bindgen_out.join("gsx_wasm_bg.wasm"))
        .arg("-o")
        .arg(dist.join("gsx.wasm")))?;

    let glue = bindgen_out.join("gsx_wasm.js");
    let glue = read(&glue)?;
    if !glue.starts_with("let wasm_bindgen = ") {
        return Err("the wasm-bindgen glue does not start with `let wasm_bindgen = `".to_owned());
    }
    let template = root.join("packages/npm/src/gsx.js");
    let text = read(&template)?;
    for marker in [GLUE_MARKER, "'@VERSION@'", "Number('@FACT_MAX_ITEMS@')"] {
        if text.matches(marker).count() != 1 {
            return Err(format!("{} needs one {marker}", template.display()));
        }
    }
    let text = text
        .replace(GLUE_MARKER, glue.trim_end())
        .replace("'@VERSION@'", &format!("'{version}'"))
        .replace("Number('@FACT_MAX_ITEMS@')", &FACT_MAX_ITEMS.to_string());
    write(&dist.join("gsx.js"), &text)?;
    copy(&root.join("packages/npm/src/gsx.d.ts"), &dist.join("gsx.d.ts"))?;
    copy(&root.join("schema/gsx-1.schema.json"), &dist.join("gsx-1.schema.json"))?;
    copy(&root.join("packages/npm/readme.md"), &dist.join("README.md"))?;
    copy(&manifest, &dist.join("package.json"))?;
    package_inventory("stage", "npm", dist, &version, "")
}

fn swift_version(package: &Path, version: &str, check: bool) -> Result {
    let path = package.join("packages/swift/Sources/GSX/PackageVersion.swift");
    let source = format!("extension GSX {{\n    static let packageVersion = \"{version}\"\n}}\n");
    if check {
        if read(&path)? != source {
            return Err(format!("{} is stale: expected {version}", path.display()));
        }
        return Ok(());
    }
    write(&path, &source)
}

fn xcframework() -> Result {
    let _lock = lock_product("swift")?;
    let version = version()?;
    build_xcframework(&version, &root().join("target/staging/xcframework"), &root().join("packages/swift"))?;
    swift_version(&root(), &version, false)
}

fn build_xcframework(version: &str, work: &Path, out: &Path) -> Result {
    let root = root();
    header(true)?;
    let mut libraries = Vec::new();
    for target in APPLE_TARGETS {
        run(ffi_build("staticlib")?.env("MACOSX_DEPLOYMENT_TARGET", MACOS).args(["--target", target]))?;
        libraries.push(build_dir().join(format!("{target}/release/libgsx_ffi.a")));
    }

    fresh_dir(work)?;
    let headers = work.join("include/GSXFFI");
    let include = root.join("crates/gsx-ffi/include");
    for file in ["gsx.h", "module.modulemap"] {
        copy(&include.join(file), &headers.join(file))?;
    }
    let library = work.join("libgsx.a");
    lipo(&libraries, &library)?;

    let framework = out.join("GSXFFI.xcframework");
    if framework.exists() {
        fs::remove_dir_all(&framework).map_err(at(framework.display()))?;
    }
    run(Command::new("xcodebuild")
        .arg("-create-xcframework")
        .arg("-library")
        .arg(&library)
        .arg("-headers")
        .arg(work.join("include"))
        .arg("-output")
        .arg(&framework))?;
    package_inventory("stage", "swift", out, version, "")
}

fn wheel() -> Result {
    let _lock = lock_product("python")?;
    let out = root().join("packages/python/dist");
    fs::create_dir_all(&out).map_err(at(out.display()))?;
    let wheel = build_package("python", &out, None)?;
    for entry in fs::read_dir(&out).map_err(at(out.display()))? {
        let entry = entry.map_err(at(out.display()))?;
        let path = entry.path();
        if path != wheel
            && path.extension().is_some_and(|ext| ext == "whl")
            && entry.file_name().as_encoded_bytes().starts_with(b"gsx-")
            && entry.file_type().map_err(at(path.display()))?.is_file()
        {
            fs::remove_file(&path).map_err(at(path.display()))?;
        }
    }
    Ok(())
}

fn build_python(out: &Path) -> Result<String> {
    let root = root();
    let version = version()?;

    let work = out.join("wheel");
    fs::create_dir(&work).map_err(at(work.display()))?;
    let (library, platform) = if cfg!(target_os = "macos") {
        let platform = format!("macosx_{}_universal2", MACOS_WHEEL.replace('.', "_"));
        let tools = MacosWheelTools::find()?;
        let mut libraries = Vec::new();
        for target in APPLE_TARGETS {
            run(ffi_build("cdylib")?.env("SDKROOT", &tools.sdk).env("MACOSX_DEPLOYMENT_TARGET", MACOS_WHEEL).args([
                "--target",
                target,
                "--",
                "-C",
                &format!("linker={}", tools.clang),
                "-C",
                &format!("link-arg=--ld-path={}", tools.linker),
                "-C",
                "link-arg=-Wl,-install_name,@rpath/libgsx.dylib",
                "-C",
                "link-arg=-Wl,-S,-adhoc_codesign",
            ]))?;
            libraries.push(build_dir().join(format!("{target}/release/libgsx_ffi.dylib")));
        }
        let library = work.join("libgsx.dylib");
        lipo(&libraries, &library)?;
        (library, platform)
    } else if cfg!(target_os = "linux") {
        linux_library(&work)?
    } else {
        return Err(format!("wheels are built on macOS and Linux, not {}", env::consts::OS));
    };

    let tag = format!("py3-none-{platform}");
    let tree = work.join("tree");
    for file in ["__init__.py", "py.typed"] {
        copy(&root.join("packages/python/src/gsx").join(file), &tree.join("gsx").join(file))?;
    }
    copy(&library, &tree.join("gsx").join(library.file_name().ok_or("library has no name")?))?;
    package_inventory("stage", "python", &tree, &version, &platform)?;

    let wheel = format!("gsx-{version}-{tag}.whl");
    run(Command::new(python())
        .arg(root.join("xtask/package.py"))
        .arg("zip")
        .arg(&tree)
        .arg(out.join(&wheel))
        .arg(&version))?;
    Ok(wheel)
}

struct MacosWheelTools {
    clang: String,
    linker: String,
    sdk: String,
}

impl MacosWheelTools {
    fn find() -> Result<Self> {
        Ok(Self {
            clang: macos_xcrun(&["--find", "clang"])?,
            linker: macos_xcrun(&["--find", "ld"])?,
            sdk: macos_xcrun(&["--show-sdk-path"])?,
        })
    }
}

fn macos_xcrun(args: &[&str]) -> Result<String> {
    capture(Command::new("/usr/bin/xcrun").args(["--sdk", "macosx"]).args(args))
}

fn linux_library(work: &Path) -> Result<(PathBuf, String)> {
    let musl = cfg!(target_env = "musl");
    let mut command = ffi_build("cdylib")?;
    command.args(["--", "-C", "link-arg=-Wl,-soname,libgsx.so"]);
    run(&mut command)?;
    let library = work.join("libgsx.so");
    copy(&build_dir().join("release/libgsx_ffi.so"), &library)?;
    let (family, libc) = if musl {
        let output = Command::new("ldd").output().map_err(at("ldd"))?;
        let text = String::from_utf8_lossy(&output.stderr).into_owned();
        ("musllinux", text.lines().find_map(|line| line.strip_prefix("Version ")).map(str::to_owned))
    } else {
        let text = capture(Command::new("getconf").arg("GNU_LIBC_VERSION"))?;
        ("manylinux", text.strip_prefix("glibc ").map(str::to_owned))
    };
    let libc = libc.ok_or_else(|| format!("no {family} C library version"))?;
    let version: Vec<&str> = libc.split('.').take(2).collect();
    Ok((library, format!("{family}_{}_{}", version.join("_"), env::consts::ARCH)))
}

fn lock_staging(path: &Path, busy: &str) -> Result<File> {
    let lock = File::options().create(true).append(true).open(path).map_err(at(path.display()))?;
    lock.try_lock().map_err(|error| match error {
        fs::TryLockError::WouldBlock => format!("{}: {busy}", path.display()),
        fs::TryLockError::Error(error) => format!("{}: {error}", path.display()),
    })?;
    Ok(lock)
}

fn lock_product(product: &str) -> Result<File> {
    if !matches!(product, "crate" | "npm" | "swift" | "python") {
        return Err(USAGE.to_owned());
    }
    let staging = root().join("target/staging");
    fs::create_dir_all(&staging).map_err(at(staging.display()))?;
    lock_staging(&staging.join(format!("{product}.lock")), &format!("{product} staging is busy"))
}

fn replay(bindings: &[&str]) -> Result {
    const BINDINGS: [&str; 3] = ["npm", "swift", "python"];

    let bindings = if bindings.is_empty() { &BINDINGS[..] } else { bindings };
    if let Some(binding) = bindings.iter().find(|&&binding| binding != "node" && !BINDINGS.contains(&binding)) {
        return Err(format!("replay: no binding {binding}; npm, node, swift or python"));
    }
    let mut replay = None;
    for &binding in bindings {
        let _lock = lock_product(if binding == "node" { "npm" } else { binding })?;
        let replay = match replay {
            Some(ref replay) => replay,
            None => replay.insert(Replay::prepare()?),
        };
        let out = replay_staging().join(binding);
        fresh_dir(&out)?;
        build_package(binding, &out, Some(replay))?;
    }
    Ok(())
}

fn replay_staging() -> PathBuf {
    root().join("target/staging/replay")
}

#[derive(Clone, Copy)]
enum NpmMode {
    Full,
    NodeOnly,
}

impl NpmMode {
    fn run_pnpm(self, command: &mut Command) -> Result {
        if let Self::NodeOnly = self {
            command.env("PNPM_CONFIG_OFFLINE", "true").env("PNPM_CONFIG_UPDATE_NOTIFIER", "false");
        }
        run(command)
    }
}

fn build_npm(out: &Path, mode: NpmMode) -> Result<String> {
    let stage = out.join("dist");
    stage_wasm(&stage, &out.join("bindgen"))?;
    check_wasm_budget(&stage)?;
    let version = version()?;
    let npm = format!("gsx-v{version}-npm.tgz");
    pack(&stage, &out.join(&npm), out, mode)?;
    Ok(npm)
}

fn swift_archive_name(version: &str) -> String {
    format!("gsx-v{version}-xcframework.zip")
}

fn build_swift(out: &Path) -> Result<String> {
    let version = version()?;
    build_xcframework(&version, &out.join("work"), out)?;
    let xcf = swift_archive_name(&version);
    let names = files(out)?.into_iter().filter(|name| name.starts_with("GSXFFI.xcframework/")).collect::<Vec<_>>();
    let path = out.join(&xcf);
    zip(out, &names, &path)?;
    let checksum = capture(Command::new("swift").args(["package", "compute-checksum"]).arg(&path))?;
    if checksum != sha256(&path)? {
        return Err(format!("swift package compute-checksum disagrees with SHA-256 for {xcf}"));
    }
    println!("{xcf}: SwiftPM checksum {checksum}");
    Ok(xcf)
}

fn build_crate(out: &Path) -> Result<String> {
    let name = format!("gsx-core-{}.crate", version()?);
    run(cargo().args(["package", "-p", "gsx-core", "--locked"]))?;
    copy(&build_dir().join("package").join(&name), &out.join(&name))?;
    Ok(name)
}

fn package_inventory(mode: &str, product: &str, path: &Path, version: &str, platform: &str) -> Result {
    run(Command::new(python())
        .env("RUSTC", rustc_executable())
        .arg(root().join("xtask/package.py"))
        .args([mode, product])
        .arg(path)
        .args([version, platform]))
}

fn package(product: &str, out: &Path, replay: bool) -> Result {
    let _lock = lock_product(product)?;
    let replay = replay.then(Replay::prepare).transpose()?;
    let out = env::current_dir().map_err(at("current directory"))?.join(out);
    fs::create_dir_all(&out).map_err(at(out.display()))?;
    let out = fs::canonicalize(&out).map_err(at(out.display()))?;
    let path = build_package(product, &out, replay.as_ref())?;
    println!("{}", path.display());
    Ok(())
}

fn build_package(binding: &str, out: &Path, replay: Option<&Replay>) -> Result<PathBuf> {
    let stage = TempDir::new(&out.join(".gsx-package.XXXXXXXX"))?;
    let name = match binding {
        "crate" => build_crate(&stage.0)?,
        "npm" => build_npm(&stage.0, NpmMode::Full)?,
        "node" => build_npm(&stage.0, NpmMode::NodeOnly)?,
        "swift" => build_swift(&stage.0)?,
        "python" => build_python(&stage.0)?,
        _ => return Err(USAGE.to_owned()),
    };
    let archive = stage.0.join(&name);
    check_package(binding, &archive, replay)?;
    let path = out.join(name);
    fs::rename(archive, &path).map_err(at(path.display()))?;
    Ok(path)
}

fn check_package(binding: &str, archive: &Path, replay: Option<&Replay>) -> Result {
    let version = version()?;
    let product = if binding == "node" { "npm" } else { binding };
    package_inventory("check", product, archive, &version, "")?;
    match (binding, replay) {
        ("npm", Some(replay)) => check_npm(archive, replay, NpmMode::Full),
        ("node", Some(replay)) => check_npm(archive, replay, NpmMode::NodeOnly),
        ("swift", Some(replay)) => check_swift(archive, replay, &version),
        ("python", Some(replay)) => check_python(archive, replay),
        _ => Ok(()),
    }
}

fn pack(from: &Path, tgz: &Path, staging: &Path, mode: NpmMode) -> Result {
    let root = root();
    let staged = staging.join("npm");
    fresh_dir(&staged)?;
    copy(from, &staged)?;
    let pack = staging.join("pack");
    fresh_dir(&pack)?;
    if let NpmMode::NodeOnly = mode {
        for file in ["pnpm-lock.yaml", "pnpm-workspace.yaml"] {
            copy(&root.join("packages/npm").join(file), &staged.join(file))?;
        }
    }
    mode.run_pnpm(Command::new("pnpm").args(["pack", "--pack-destination"]).arg(&pack).current_dir(&staged))?;
    let packed = fs::read_dir(&pack)
        .map_err(at(pack.display()))?
        .collect::<std::io::Result<Vec<_>>>()
        .map_err(at(pack.display()))?;
    let [archive] = packed.as_slice() else {
        return Err("pnpm pack did not produce one archive".to_owned());
    };
    copy(&archive.path(), tgz)
}

fn sha256(path: &Path) -> Result<String> {
    let file = fs::File::open(path).map_err(at(path.display()))?;
    let sum = capture(Command::new("sha256sum").stdin(file))?;
    sum.split_whitespace()
        .next()
        .filter(|hash| hash.len() == 64 && hash.bytes().all(|b| b.is_ascii_hexdigit()))
        .map(str::to_owned)
        .ok_or_else(|| format!("no SHA-256 for {}", path.display()))
}

fn pin(check: bool, archive: Option<&Path>) -> Result {
    let _lock = lock_product("swift")?;
    let version = version()?;
    let name = swift_archive_name(&version);
    let archive = match archive {
        Some(path) if path.is_dir() => path.join(&name),
        Some(path) => path.to_owned(),
        None => replay_staging().join("swift").join(&name),
    };
    if archive.file_name().and_then(|name| name.to_str()) != Some(&name) || !archive.is_file() {
        return Err(format!("{}: expected the Swift archive {name}", archive.display()));
    }
    package_inventory("check", "swift", &archive, &version, "")?;
    let checksum = sha256(&archive)?;
    let path = root().join("Package.swift");
    let text = read(&path)?;
    let url = format!("{RELEASES}/v{version}/{name}");
    let pinned = pin_swift(&text, &url, &checksum)?;
    if check && pinned != text {
        return Err(format!("Package.swift does not pin {url} ({checksum})"));
    }
    check_swift_target(&pinned, &url, &checksum)?;
    swift_version(&root(), &version, check)?;
    if !check {
        write(&path, &pinned)?;
        println!("Package.swift pins {name} {checksum}");
    }
    Ok(())
}

fn check_swift_target(manifest: &str, url: &str, checksum: &str) -> Result {
    let package = TempDir::new(&root().join("target/staging/pin.XXXXXX"))?;
    write(&package.0.join("Package.swift"), manifest)?;
    let bytes = output(Command::new("swift").current_dir(&package.0).args(["package", "dump-package"]))?;
    let description: Value = serde_json::from_slice(&bytes).map_err(|e| format!("swift package dump-package: {e}"))?;
    let targets = description["targets"].as_array().ok_or("missing Swift targets")?;
    let mut ffi = targets.iter().filter(|target| target["name"] == "GSXFFI");
    if let Some(target) = ffi.next()
        && ffi.next().is_none()
        && target["type"] == "binary"
        && target["url"] == url
        && target["checksum"] == checksum
    {
        return Ok(());
    }
    Err(format!("expected one GSXFFI binary target at {url} ({checksum})"))
}

fn pin_swift(text: &str, url: &str, checksum: &str) -> Result<String> {
    let mut found = (false, false);
    let pinned: Vec<String> = text
        .lines()
        .map(|line| {
            if line.starts_with("    url: \"") && !found.0 {
                found.0 = true;
                format!("    url: \"{url}\",")
            } else if line.starts_with("    checksum: \"") && !found.1 {
                found.1 = true;
                format!("    checksum: \"{checksum}\"")
            } else {
                line.to_owned()
            }
        })
        .collect();
    if found != (true, true) {
        return Err("Package.swift has no `let release = (url:, checksum:)` to pin".to_owned());
    }
    Ok(pinned.join("\n") + "\n")
}

struct TempDir(PathBuf);

impl TempDir {
    fn new(template: &Path) -> Result<Self> {
        Ok(Self(capture(Command::new("mktemp").arg("-d").arg(template))?.into()))
    }
}

impl Drop for TempDir {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.0) {
            eprintln!("{}: {error}", self.0.display());
        }
    }
}

struct Replay {
    dir: TempDir,
    _lock: File,
    inputs: Vec<PathBuf>,
    expected: PathBuf,
}

impl Replay {
    fn prepare() -> Result<Self> {
        Self::prepare_inputs().map_err(|error| format!("incomplete replay during preparation: {error}"))
    }

    fn prepare_inputs() -> Result<Self> {
        let staging = replay_staging();
        fs::create_dir_all(&staging).map_err(at(staging.display()))?;
        let lock = lock_staging(&staging.join("run.lock"), "another replay is running")?;
        let dir = TempDir::new(&staging.join("r.XXXXXX"))?;
        let expected = dir.0.join("expected.tsv");
        let mut original = CORPUS.map(|file| root().join(file));
        let [projection, media, sizes, limits, ceilings] =
            ["projection", "media", "sizes", "limits", "ceilings"].map(|name| dir.0.join(format!("{name}.jsonl")));
        corpus::projection(&original, &root().join(SELECTION), &projection)?;
        let documents = dir.0.join("document.jsonl");
        corpus::documents(&original[0], &root().join("testdata/corpus/editor.jsonl"), EDITOR_PREFIXES, &documents)?;
        original[0] = documents;
        corpus::media(&media)?;
        corpus::sizes(&sizes)?;
        corpus::limits(&limits)?;
        corpus::ceilings(&ceilings)?;
        let mut inputs = Vec::from(original);
        inputs.extend([projection, media, sizes, limits, ceilings]);
        corpus::expectations(&inputs, &expected)?;
        Ok(Self { dir, _lock: lock, inputs, expected })
    }

    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(program);
        command.env("TMPDIR", &self.dir.0);
        command
    }

    fn consume(&self, binding: &str, command: &mut Command, out: &Path, skips_ill_formed: bool) -> Result {
        let status = command
            .arg(out)
            .args(&self.inputs)
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map_err(|e| format!("{binding}: incomplete replay starting consumer: {e}"))?;
        corpus::compare(binding, &self.expected, out, skips_ill_formed, status.success())
            .map_err(|error| format!("{binding}: incomplete replay ({status}): {error}"))?
            .finish(binding)
    }
}

fn schema_when() -> Result<String> {
    let schema = read_json(&root().join("schema/gsx-1.schema.json"))?;
    let when = schema
        .pointer("/$defs/target/properties/features/items/properties/conditions/items/properties/when/enum")
        .filter(|value| value.as_array().is_some_and(|items| !items.is_empty() && items.iter().all(Value::is_string)))
        .ok_or("schema When enum must be a nonempty array of strings")?;
    Ok(when.to_string())
}

fn install_npm(tgz: &Path, consumer: &Path, mode: NpmMode) -> Result {
    fresh_dir(consumer)?;
    write(&consumer.join("package.json"), "{ \"private\": true, \"type\": \"module\" }\n")?;
    mode.run_pnpm(
        Command::new("pnpm")
            .env("TMPDIR", consumer)
            .args(["add", "--offline", "--ignore-scripts"])
            .arg(tgz)
            .current_dir(consumer),
    )
}

fn check_npm(tgz: &Path, replay: &Replay, mode: NpmMode) -> Result {
    let root = root();
    let consumer = replay.dir.0.join("npm");
    install_npm(tgz, &consumer, mode)?;
    check_wasm_budget(&consumer.join("node_modules/@meritt/gsx-wasm"))?;
    let npm = root.join("packages/npm");
    let tools = consumer.join("tools");
    for file in ["package.json", "pnpm-lock.yaml", "pnpm-workspace.yaml"] {
        copy(&npm.join(file), &tools.join(file))?;
    }
    let types = consumer.join("replay.ts");
    copy(&npm.join("test/replay.ts"), &types)?;
    write(&consumer.join("schema-when.d.ts"), &format!("export type ExpectedWhen = {}[number];\n", schema_when()?))?;
    mode.run_pnpm(
        replay.command("pnpm").args(["install", "--frozen-lockfile", "--ignore-scripts"]).current_dir(&tools),
    )?;
    mode.run_pnpm(
        replay
            .command("pnpm")
            .args(["exec", "tsc", "--noEmit", "--strict", "--module", "nodenext", "--target", "esnext"])
            .arg(types)
            .current_dir(&tools),
    )?;
    let label = match mode {
        NpmMode::Full => {
            copy(&npm.join("test/browser.mjs"), &consumer.join("browser.mjs"))?;
            run(Command::new("node").arg("browser.mjs").current_dir(&consumer))?;
            "npm"
        }
        NpmMode::NodeOnly => "node (browser smoke test skipped)",
    };
    copy(&npm.join("test/replay.mjs"), &consumer.join("replay.mjs"))?;
    let out = consumer.join("replay.jsonl");
    replay.consume(label, replay.command("node").arg("replay.mjs").current_dir(&consumer), &out, false)
}

fn check_swift(zip: &Path, replay: &Replay, version: &str) -> Result {
    let root = root();
    let consumer = replay.dir.0.join("swift");
    fresh_dir(&consumer)?;
    run(replay
        .command(python())
        .arg(root.join("xtask/package.py"))
        .arg("stage-swift-consumer")
        .arg(&root)
        .arg(zip)
        .arg(&consumer)
        .arg(root.join("packages/swift/Replay/main.swift")))?;
    let package = consumer.join("gsx");
    swift_version(&package, version, false)?;
    run(replay.command("swift").arg("test").arg("--package-path").arg(package))?;
    let app = consumer.join("app");
    let out = consumer.join("replay.jsonl");
    run(replay
        .command("swift")
        .args(["build", "-c", "release", "--package-path"])
        .arg(&app)
        .args(["--product", "App"]))?;
    replay.consume(
        "swift",
        replay.command("swift").args(["run", "--skip-build", "-c", "release", "--package-path"]).arg(&app).arg("App"),
        &out,
        true,
    )
}

fn check_python(wheel: &Path, replay: &Replay) -> Result {
    let configured = python();
    let runtime = env::var_os("GSX_REPLAY_PYTHON").map_or_else(|| configured.clone(), PathBuf::from);
    let alternate = (runtime != configured).then_some(&configured);
    std::thread::scope(|scope| {
        let alternate =
            alternate.map(|runtime| scope.spawn(move || replay_python(wheel, replay, runtime, "python-alternate")));
        let primary = replay_python(wheel, replay, &runtime, "python");
        let alternate = alternate.map_or(Ok(()), |run| {
            run.join().unwrap_or_else(|_| Err("python-alternate: incomplete replay, worker panicked".into()))
        });
        match (primary, alternate) {
            (Err(first), Err(second)) => Err(format!("{first}\n{second}")),
            (result, Ok(())) | (Ok(()), result) => result,
        }
    })
}

fn replay_python(wheel: &Path, replay: &Replay, runtime: &Path, label: &str) -> Result {
    let root = root();
    let consumer = replay.dir.0.join(label);
    fresh_dir(&consumer)?;
    let venv = consumer.join("venv");
    run(replay.command(runtime).args(["-m", "venv"]).arg(&venv))?;
    let python = venv.join("bin/python");
    run(replay.command(&python).args(["-m", "pip", "install", "--quiet", "--no-index", "--no-deps"]).arg(wheel))?;
    copy(&root.join("packages/python/test/replay.py"), &consumer.join("replay.py"))?;
    let out = consumer.join("replay.jsonl");
    replay.consume(
        label,
        replay.command(&python).env("GSX_REPLAY_WHEN", schema_when()?).arg("-I").arg(consumer.join("replay.py")),
        &out,
        false,
    )
}

fn python() -> PathBuf {
    tool("GSX_PYTHON", None, "python3")
}

fn files(dir: &Path) -> Result<Vec<String>> {
    let mut files = Vec::new();
    let mut stack = vec![dir.to_path_buf()];
    while let Some(path) = stack.pop() {
        if path.is_dir() {
            for entry in fs::read_dir(&path).map_err(at(path.display()))? {
                stack.push(entry.map_err(at(path.display()))?.path());
            }
        } else {
            let name = path.strip_prefix(dir).map_err(at(path.display()))?;
            files.push(name.to_str().ok_or_else(|| format!("{} is not UTF-8", path.display()))?.to_owned());
        }
    }
    files.sort();
    Ok(files)
}

fn zip(dir: &Path, files: &[String], to: &Path) -> Result {
    let epoch: u64 = SOURCE_DATE_EPOCH.parse().map_err(|e| format!("SOURCE_DATE_EPOCH: {e}"))?;
    let times = fs::FileTimes::new().set_modified(std::time::UNIX_EPOCH + std::time::Duration::from_secs(epoch));
    for name in files {
        let path = dir.join(name);
        fs::File::open(&path).and_then(|file| file.set_times(times)).map_err(at(path.display()))?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o644)).map_err(at(path.display()))?;
    }
    if to.exists() {
        fs::remove_file(to).map_err(at(to.display()))?;
    }
    let mut command = Command::new("zip");
    command.args(["-X", "-D", "-q", "-@"]).arg(to).current_dir(dir).env("TZ", "UTC").stdin(Stdio::piped());
    eprintln!("+ {}", show(&command));
    let mut child = command.spawn().map_err(at(show(&command)))?;
    let mut stdin = child.stdin.take().ok_or("zip has no stdin")?;
    stdin.write_all(format!("{}\n", files.join("\n")).as_bytes()).map_err(at(show(&command)))?;
    drop(stdin);
    let status = child.wait().map_err(at(show(&command)))?;
    if status.success() { Ok(()) } else { Err(format!("{} failed: {status}", show(&command))) }
}

fn report_wasm_size(dist: &Path) -> Result<u64> {
    let size = output(Command::new("gzip").arg("-9c").arg(dist.join("gsx.wasm")))?.len() as u64;
    let margin = size.abs_diff(WASM_GZIP_BUDGET);
    let label = if size > WASM_GZIP_BUDGET { "over" } else { "remaining" };
    println!("gsx.wasm: {size} bytes in gzip -9, budget {WASM_GZIP_BUDGET}, {margin} bytes {label}");
    Ok(size)
}

fn check_wasm_budget(dist: &Path) -> Result {
    let size = report_wasm_size(dist)?;
    if size > WASM_GZIP_BUDGET {
        return Err(format!("gsx.wasm is {size} bytes in gzip, over the budget of {WASM_GZIP_BUDGET}"));
    }
    Ok(())
}

fn regenerate() -> Result {
    corpus::regenerate(&root().join("testdata/corpus"))?;
    run(cargo()
        .args(["test", "-p", "gsx-core", "--test", "editor", "--locked", "--", "matches_syntax_and_editor_corpus"])
        .env("GSX_BLESS", "1"))
}

fn bench_revision() -> (Option<String>, Option<bool>) {
    if !root().join(".git").exists() || git(&["rev-parse", "--show-prefix"]).as_deref() != Ok("") {
        return (None, None);
    }
    let commit = git(&["rev-parse", "--verify", "HEAD^{commit}"]).ok();
    let dirty = git(&["--no-optional-locks", "status", "--porcelain", "--untracked-files=normal"])
        .ok()
        .map(|status| !status.is_empty());
    (commit, dirty)
}

fn bench_source_hashes() -> Result<Vec<u8>> {
    let mut command = Command::new("sha256sum");
    command.current_dir(root()).args([
        ".cargo/config.toml",
        "Cargo.toml",
        "Cargo.lock",
        "rust-toolchain.toml",
        "packages/npm/package.json",
        "packages/npm/pnpm-lock.yaml",
        "packages/npm/pnpm-workspace.yaml",
        "packages/npm/test/bench.mjs",
        "tools/bench/summary.mjs",
    ]);
    for dir in ["crates", "xtask", "packages/npm/src"] {
        for file in files(&root().join(dir))? {
            command.arg(Path::new(dir).join(file));
        }
    }
    output(&mut command)
}

fn bench_inputs(dir: &Path) -> Result<BTreeMap<&'static str, String>> {
    ["cases.json", "typical.jsonl"].into_iter().map(|name| Ok((name, sha256(&dir.join(name))?))).collect()
}

fn bench(out: Option<&str>, wasm_build: bool) -> Result {
    let root = root();
    let (commit, dirty) = bench_revision();
    let sources = bench_source_hashes()?;
    let out = if let Some(out) = out {
        env::current_dir().map_err(|e| e.to_string())?.join(out)
    } else {
        let commit = git(&["rev-parse", "--short=7", commit.as_deref().ok_or("unknown source, specify --out")?])?;
        let name = if wasm_build { "gsx-wasm" } else { "gsx" };
        root.join(format!("testdata/bench/baseline/{name}-{commit}.json"))
    };
    let dir = TempDir::new(&env::temp_dir().join("gsx-bench.XXXXXXXX"))?;
    let report = dir.0.join("report.json");
    let summary = dir.0.join("report.md");
    let inputs = root.join("testdata/bench");
    let snapshot = dir.0.join("inputs");
    let hashes = bench_inputs(&inputs)?;
    for name in hashes.keys() {
        copy(&inputs.join(name), &snapshot.join(name))?;
    }
    if bench_inputs(&snapshot)? != hashes {
        return Err("benchmark inputs changed during capture".into());
    }
    let mut reference = json!({
        "commit": commit,
        "dirty": dirty,
        "inputsSha256": hashes,
        "cargo": capture(cargo().arg("--version"))?,
        "rustc": capture(rustc().arg("--version"))?,
        "profile": if wasm_build { "wasm" } else { "bench" },
    });
    let mut command = if wasm_build {
        let dist = dir.0.join("dist");
        let archive = dir.0.join("gsx.tgz");
        let consumer = dir.0.join("consumer");
        let mode = NpmMode::NodeOnly;
        stage_wasm(&dist, &dir.0.join("bindgen"))?;
        pack(&dist, &archive, &dir.0, mode)?;
        check_package("npm", &archive, None)?;
        install_npm(&archive, &consumer, mode)?;
        copy(&root.join("packages/npm/test/bench.mjs"), &consumer.join("bench.mjs"))?;
        reference["archiveSha256"] = sha256(&archive)?.into();
        reference["wasmBindgen"] = locked_version("wasm-bindgen")?.into();
        reference["binaryen"] = BINARYEN.into();
        reference["wasmOptFlags"] = json!(WASM_OPT_FLAGS);
        reference["wasmGzipBudgetBytes"] = WASM_GZIP_BUDGET.into();
        let mut node = Command::new("node");
        node.current_dir(consumer).arg("bench.mjs").arg(&report);
        node
    } else {
        reference["criterion"] = locked_version("criterion")?.into();
        let mut native = cargo();
        native
            .args(["bench", "-p", "gsx-core", "--bench", "parse", "--locked"])
            .env("CRITERION_HOME", dir.0.join("criterion"))
            .env("GSX_BENCH_REPORT", &report);
        native
    };
    run(command.env("GSX_BENCH_INPUTS", &snapshot).env("GSX_BENCH_REFERENCE", reference.to_string()))?;
    run(Command::new("node").arg(root.join("tools/bench/summary.mjs")).arg(&report).arg(&summary))?;
    if bench_inputs(&inputs)? != hashes {
        return Err("benchmark inputs changed during the run".into());
    }
    if bench_revision() != (commit, dirty) || bench_source_hashes()? != sources {
        return Err("benchmark source changed during the run".into());
    }
    copy(&summary, &out.with_extension("md"))?;
    copy(&report, &out)
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask sits in the workspace root").to_path_buf()
}

fn build_dir() -> PathBuf {
    root().join(env::var_os("CARGO_TARGET_DIR").unwrap_or_else(|| "target".into()))
}

fn version() -> Result<String> {
    Ok(workspace()?.0)
}

fn workspace() -> Result<(String, PathBuf)> {
    let text = capture(cargo().args(["metadata", "--format-version", "1", "--no-deps", "--locked"]))?;
    let metadata: Value = serde_json::from_str(&text).map_err(|e| format!("cargo metadata: {e}"))?;
    let version = metadata["packages"]
        .as_array()
        .and_then(|packages| packages.iter().find(|p| p["name"] == "gsx-core"))
        .and_then(|p| p["version"].as_str())
        .ok_or("cargo metadata has no gsx-core")?;
    let target_dir = metadata["target_directory"].as_str().ok_or("cargo metadata has no target_directory")?;
    Ok((version.to_owned(), target_dir.into()))
}

fn locked_version(name: &str) -> Result<String> {
    let id = capture(cargo().args(["pkgid", "--locked", "-p", name]))?;
    id.rsplit_once('@').map(|(_, version)| version.to_owned()).ok_or_else(|| format!("cargo pkgid {name}: {id}"))
}

fn cargo() -> Command {
    let mut command = Command::new(env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    command.current_dir(root());
    command
}

fn rustc_executable() -> PathBuf {
    tool("RUSTC", None, "rustc")
}

fn rustc() -> Command {
    let mut command = Command::new(rustc_executable());
    command.current_dir(root());
    command
}

fn git(args: &[&str]) -> Result<String> {
    capture(Command::new("git").args(args).current_dir(root()))
}

fn ffi_build(crate_type: &str) -> Result<Command> {
    let mut command = release_cargo()?;
    command.args(["rustc", "-p", "gsx-ffi", "--lib", "--crate-type", crate_type, "--release", "--locked"]);
    Ok(command)
}

fn lipo(libraries: &[PathBuf], output: &Path) -> Result {
    run(Command::new("lipo").arg("-create").args(libraries).arg("-output").arg(output))
}

fn release_cargo() -> Result<Command> {
    let sysroot = capture(rustc().args(["--print", "sysroot"]))?;
    let version = capture(rustc().arg("-vV"))?;
    let commit = version
        .lines()
        .find_map(|line| line.strip_prefix("commit-hash: "))
        .ok_or_else(|| format!("rustc -vV has no commit-hash: {version}"))?;
    let home = env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| env::var_os("HOME").map(|home| PathBuf::from(home).join(".cargo")))
        .ok_or("neither CARGO_HOME nor HOME is set")?;
    let mut flags = vec![
        format!("--remap-path-prefix={}=/gsx", root().display()),
        format!("--remap-path-prefix={}=/cargo", home.display()),
        format!("--remap-path-prefix={sysroot}/lib/rustlib/src/rust=/rustc/{commit}"),
    ];
    if cfg!(target_env = "musl") {
        flags.push("-Ctarget-feature=-crt-static".to_owned());
    }
    let mut command = cargo();
    command
        .env("RUSTC", rustc_executable())
        .env("SOURCE_DATE_EPOCH", SOURCE_DATE_EPOCH)
        .env("CARGO_ENCODED_RUSTFLAGS", flags.join("\x1f"));
    Ok(command)
}

fn tool(var: &str, local: Option<PathBuf>, name: &str) -> PathBuf {
    env::var_os(var).map(PathBuf::from).or_else(|| local.filter(|path| path.is_file())).unwrap_or_else(|| name.into())
}

fn run(command: &mut Command) -> Result {
    eprintln!("+ {}", show(command));
    let status = command.status().map_err(at(show(command)))?;
    if status.success() { Ok(()) } else { Err(format!("{} failed: {status}", show(command))) }
}

fn output(command: &mut Command) -> Result<Vec<u8>> {
    let output = command.stderr(Stdio::inherit()).output().map_err(at(show(command)))?;
    if !output.status.success() {
        return Err(format!("{} failed: {}", show(command), output.status));
    }
    Ok(output.stdout)
}

fn capture(command: &mut Command) -> Result<String> {
    String::from_utf8(output(command)?).map(|s| s.trim().to_owned()).map_err(at(show(command)))
}

fn show(command: &Command) -> String {
    let mut words = vec![command.get_program().to_string_lossy()];
    words.extend(command.get_args().map(|arg| arg.to_string_lossy()));
    words.join(" ")
}

fn fresh_dir(path: &Path) -> Result {
    if path.exists() {
        fs::remove_dir_all(path).map_err(at(path.display()))?;
    }
    fs::create_dir_all(path).map_err(at(path.display()))
}

fn copy(from: &Path, to: &Path) -> Result {
    if let Some(parent) = to.parent() {
        fs::create_dir_all(parent).map_err(at(parent.display()))?;
    }
    if from.is_dir() {
        fs::create_dir_all(to).map_err(at(to.display()))?;
        for entry in fs::read_dir(from).map_err(at(from.display()))? {
            let entry = entry.map_err(at(from.display()))?;
            copy(&entry.path(), &to.join(entry.file_name()))?;
        }
        Ok(())
    } else {
        fs::copy(from, to).map(drop).map_err(at(from.display()))
    }
}

fn read(path: &Path) -> Result<String> {
    fs::read_to_string(path).map_err(at(path.display()))
}

fn read_json(path: &Path) -> Result<Value> {
    serde_json::from_str(&read(path)?).map_err(at(path.display()))
}

fn write(path: &Path, text: &str) -> Result {
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent).map_err(at(parent.display()))?;
    }
    fs::write(path, text).map_err(at(path.display()))
}

fn at<E: Display>(what: impl Display) -> impl FnOnce(E) -> String {
    let what = what.to_string();
    move |error| format!("{what}: {error}")
}
