mod corpus;

use std::fmt::Display;
use std::io::Write;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode, Stdio};
use std::{env, fs};

use gsx_core::document;
use gsx_core::project::FACT_MAX_ITEMS;
use serde_json::{Value, json};

const USAGE: &str = "usage: cargo xtask header [--check] | wasm | xcframework | wheel | replay [npm|swift|python]... \
                     | macos-wheel-environment [--local] \
                     | package <crate|npm|swift|python> <dir> [--replay] \
                     | verify-package <crate|npm|swift|python> <archive> \
                     | dist [<dir>] [--wheels <dir>] | pin [--check] [<swift-zip-or-dir>] \
                     | corpus | bench [--wasm] [--out <file>]";

const RELEASES: &str = "https://github.com/meritt/gsx.rs/releases/download";

const BINARYEN: &str = "133";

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

const WASM_GZIP_BUDGET: u64 = 375_000;

const GLUE_MARKER: &str = "/* @glue */";

const MACOS: &str = "27.0";

const WHEEL_PLATFORMS: &str = include_str!("../wheel-platforms.txt");

const SOURCE_DATE_EPOCH: &str = "315532800";

const APPLE_TARGETS: [&str; 2] = ["aarch64-apple-darwin", "x86_64-apple-darwin"];

const CORPUS: [&str; 2] = ["testdata/corpus/document.jsonl", "testdata/corpus/diagnostics.jsonl"];
const SELECTION: &str = "testdata/corpus/targets/x-plain.jsonl";

type Result<T = ()> = std::result::Result<T, String>;

fn main() -> ExitCode {
    let args: Vec<String> = env::args().skip(1).collect();
    let args: Vec<&str> = args.iter().map(String::as_str).collect();
    let result = match args.as_slice() {
        ["header"] => header(false),
        ["header", "--check"] => header(true),
        ["wasm"] => wasm().map(drop),
        ["xcframework"] => xcframework().map(drop),
        ["wheel"] => wheel().and_then(|path| check_package("python", &path, false, None)),
        ["macos-wheel-environment"] => macos_wheel_environment(false),
        ["macos-wheel-environment", "--local"] => macos_wheel_environment(true),
        ["replay", bindings @ ..] => replay(bindings),
        ["package", product, out] => package(product, Path::new(out), false),
        ["package", product, out, "--replay"] => package(product, Path::new(out), true),
        ["verify-package", product, archive] => verify_package(product, Path::new(archive)),
        ["dist"] => dist(None, None),
        ["dist", "--wheels", wheels] => dist(None, Some(Path::new(wheels))),
        ["dist", dir] => dist(Some(Path::new(dir)), None),
        ["dist", dir, "--wheels", wheels] => dist(Some(Path::new(dir)), Some(Path::new(wheels))),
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
    let root = root();
    let version = version()?;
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
    if !found.starts_with(&format!("wasm-opt version {BINARYEN}")) {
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
    let module = build_dir().join("wasm32-unknown-unknown/wasm/gsx_wasm.wasm");
    let bindgen_out = root.join("target/staging/bindgen");
    fresh_dir(&bindgen_out)?;
    run(Command::new(&bindgen)
        .args(["--target", "no-modules", "--no-typescript", "--out-dir"])
        .arg(&bindgen_out)
        .arg(&module))?;

    let dist = root.join("packages/npm/dist");
    fresh_dir(&dist)?;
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
    copy(&manifest, &dist.join("package.json"))?;
    package_inventory("stage", "npm", &dist, &version, "")?;
    Ok(dist)
}

fn xcframework() -> Result<PathBuf> {
    let root = root();
    header(true)?;
    let mut libraries = Vec::new();
    for target in APPLE_TARGETS {
        run(ffi_build("staticlib")?.env("MACOSX_DEPLOYMENT_TARGET", MACOS).args(["--target", target]))?;
        libraries.push(build_dir().join(format!("{target}/release/libgsx_ffi.a")));
    }

    let work = root.join("target/staging/xcframework");
    fresh_dir(&work)?;
    let headers = work.join("include/GSXFFI");
    let include = root.join("crates/gsx-ffi/include");
    for file in ["gsx.h", "module.modulemap"] {
        copy(&include.join(file), &headers.join(file))?;
    }
    let library = work.join("libgsx.a");
    lipo(&libraries, &library)?;

    let framework = root.join("packages/swift/GSXFFI.xcframework");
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
    package_inventory("stage", "swift", framework.parent().ok_or("framework has no parent")?, &version()?, "")?;
    Ok(framework)
}

fn wheel() -> Result<PathBuf> {
    let root = root();
    let version = version()?;

    let work = root.join("target/staging/wheel");
    fresh_dir(&work)?;
    let (library, platform) = if cfg!(target_os = "macos") {
        let (platform, minimum) = macos_wheel_platform()?;
        let tools = MacosWheelTools::find()?;
        let mut libraries = Vec::new();
        for target in APPLE_TARGETS {
            run(ffi_build("cdylib")?.env("SDKROOT", &tools.sdk).env("MACOSX_DEPLOYMENT_TARGET", &minimum).args([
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
        (library, platform.to_owned())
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

    let out = root.join("packages/python/dist");
    fresh_dir(&out)?;
    let wheel = out.join(format!("gsx-{version}-{tag}.whl"));
    run(Command::new(python()).arg(root.join("xtask/package.py")).arg("zip").arg(&tree).arg(&wheel).arg(&version))?;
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

fn macos_wheel_environment(local: bool) -> Result {
    if !cfg!(target_os = "macos") {
        return Err("macos-wheel-environment requires macOS".to_owned());
    }
    let image = if local {
        json!({"provider": "local"})
    } else {
        let image_field = |key| {
            env::var(key)
                .ok()
                .filter(|value| !value.trim().is_empty())
                .ok_or_else(|| format!("missing macOS runner image identity ({key})"))
        };
        json!({"provider": "github-actions", "os": image_field("ImageOS")?, "version": image_field("ImageVersion")?})
    };
    let tools = MacosWheelTools::find()?;
    let clang = capture(Command::new(tools.clang).arg("--version"))?;
    let linker = capture(Command::new(tools.linker).arg("-version_details"))?;
    let linker: Value = serde_json::from_str(&linker).map_err(at("ld -version_details"))?;
    let python = capture(Command::new(python()).args([
        "-I",
        "-c",
        "import platform, zlib; print(platform.python_version(), zlib.ZLIB_RUNTIME_VERSION)",
    ]))?;
    let (python, zlib) = python.split_once(' ').ok_or("Python did not report its version and zlib version")?;
    let (_, minimum) = macos_wheel_platform()?;
    let identity = json!({
        "image": image,
        "host_arch": env::consts::ARCH,
        "macos_build": capture(Command::new("/usr/bin/sw_vers").arg("-buildVersion"))?,
        "rustc": capture(rustc().arg("-vV"))?,
        "cargo": capture(cargo().arg("-Vv"))?,
        "xcode": macos_xcrun(&["xcodebuild", "-version"])?,
        "sdk": macos_xcrun(&["--show-sdk-version"])?,
        "sdk_build": macos_xcrun(&["--show-sdk-build-version"])?,
        "clang": clang.lines().next().ok_or("clang --version returned no version")?,
        "ld": linker,
        "python": python,
        "zlib": zlib,
        "deployment_targets": {APPLE_TARGETS[0]: minimum, APPLE_TARGETS[1]: minimum},
    });
    println!("{identity:#}");
    Ok(())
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

fn replay(bindings: &[&str]) -> Result {
    const BINDINGS: [&str; 3] = ["npm", "swift", "python"];

    let bindings = if bindings.is_empty() { &BINDINGS[..] } else { bindings };
    if let Some(binding) = bindings.iter().find(|binding| !BINDINGS.contains(binding)) {
        return Err(format!("replay: no binding {binding}; npm, swift or python"));
    }
    let replay = Replay::prepare(&env::temp_dir())?;
    for binding in bindings {
        let out = replay_staging(binding);
        fresh_dir(&out)?;
        check_package(binding, &build_package(binding, &out)?, true, Some(&replay))?;
    }
    Ok(())
}

fn replay_staging(binding: &str) -> PathBuf {
    root().join("target/staging/replay").join(binding)
}

fn build_npm(out: &Path) -> Result<String> {
    let stage = wasm()?;
    check_wasm_budget(&stage.join("gsx.wasm"))?;
    let version = version()?;
    let npm = format!("gsx-v{version}-npm.tgz");
    pack(&stage, &out.join(&npm))?;
    Ok(npm)
}

fn swift_archive_name(version: &str) -> String {
    format!("gsx-v{version}-xcframework.zip")
}

fn build_swift(out: &Path) -> Result<String> {
    let framework = xcframework()?;
    let version = version()?;
    let xcf = swift_archive_name(&version);
    let parent = framework.parent().ok_or("the XCFramework has no parent")?;
    let names = files(parent)?.into_iter().filter(|name| name.starts_with("GSXFFI.xcframework/")).collect::<Vec<_>>();
    let path = out.join(&xcf);
    zip(parent, &names, &path)?;
    let checksum = capture(Command::new("swift").args(["package", "compute-checksum"]).arg(&path))?;
    if checksum != sha256(&path)? {
        return Err(format!("swift package compute-checksum disagrees with SHA-256 for {xcf}"));
    }
    println!("{xcf}: SwiftPM checksum {checksum}");
    Ok(xcf)
}

fn build_python(out: &Path) -> Result<String> {
    deliver(&wheel()?, out)
}

fn deliver(built: &Path, out: &Path) -> Result<String> {
    let name = built.file_name().and_then(|name| name.to_str()).ok_or("the package has no name")?.to_owned();
    let path = out.join(&name);
    if fs::canonicalize(built).map_err(at(built.display()))? != path {
        copy(built, &path)?;
    }
    Ok(name)
}

fn build_crate(out: &Path) -> Result<String> {
    let version = version()?;
    run(cargo().args(["package", "-p", "gsx-core", "--locked"]))?;
    deliver(&build_dir().join(format!("package/gsx-core-{version}.crate")), out)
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
    let out = env::current_dir().map_err(at("current directory"))?.join(out);
    fs::create_dir_all(&out).map_err(at(out.display()))?;
    let out = fs::canonicalize(&out).map_err(at(out.display()))?;
    let path = build_package(product, &out)?;
    check_package(product, &path, replay, None)?;
    println!("{}", path.display());
    Ok(())
}

fn build_package(product: &str, out: &Path) -> Result<PathBuf> {
    let name = match product {
        "crate" => build_crate(out)?,
        "npm" => build_npm(out)?,
        "swift" => build_swift(out)?,
        "python" => build_python(out)?,
        _ => return Err(USAGE.to_owned()),
    };
    Ok(out.join(name))
}

fn dist(dir: Option<&Path>, wheels: Option<&Path>) -> Result {
    let version = version()?;
    let dest = match dir {
        Some(dir) => std::path::absolute(dir).map_err(at(dir.display()))?,
        None => root().join(format!("dist/v{version}")),
    };
    if dest.exists() && fs::read_dir(&dest).map_err(at(dest.display()))?.next().is_some() {
        return Err(format!("{} is not empty", dest.display()));
    }

    let parent = dest.parent().ok_or_else(|| format!("{} has no parent", dest.display()))?;
    fs::create_dir_all(parent).map_err(at(parent.display()))?;
    let replay = Replay::prepare(parent)?;
    let out = replay.dir.join("packages");
    let staged = replay.dir.join("release");
    fs::create_dir(&out).map_err(at(out.display()))?;
    let products = ["crate", "npm", "swift", "python"];
    let archives = products.into_iter().map(|product| build_package(product, &out)).collect::<Result<Vec<_>>>()?;
    let mut command = Command::new(python());
    command.arg(root().join("xtask/release.py")).args(["dist", &version]).arg(&out).arg(&staged);
    if let Some(wheels) = wheels {
        command.arg("--wheels").arg(wheels);
    }
    run(&mut command)?;
    for (product, archive) in products.into_iter().zip(archives) {
        let name = archive.file_name().ok_or_else(|| format!("{} has no filename", archive.display()))?;
        check_package(product, &staged.join(name), true, Some(&replay))?;
    }
    fs::rename(&staged, &dest).map_err(at(dest.display()))?;
    println!("{}", dest.display());
    Ok(())
}

fn verify_package(product: &str, archive: &Path) -> Result {
    let archive = fs::canonicalize(archive).map_err(at(archive.display()))?;
    check_package(product, &archive, true, None)
}

fn check_package(product: &str, archive: &Path, install: bool, replay: Option<&Replay>) -> Result {
    let check: Option<fn(&Path, &Replay) -> Result> = match product {
        "npm" => Some(check_npm),
        "swift" => Some(check_swift),
        "python" => Some(check_python),
        "crate" => None,
        _ => return Err(USAGE.to_owned()),
    };
    let expected = sha256(archive)?;
    package_inventory("check", product, archive, &version()?, "")?;
    if let Some(check) = check.filter(|_| install) {
        match replay {
            Some(replay) => check(archive, replay)?,
            None => check(archive, &Replay::prepare(&env::temp_dir())?)?,
        }
    }
    if sha256(archive)? != expected {
        return Err(format!("{} changed during verification", archive.display()));
    }
    Ok(())
}

fn macos_wheel_platform() -> Result<(&'static str, String)> {
    let tag = WHEEL_PLATFORMS.lines().next().ok_or("missing macOS wheel platform")?;
    let minimum = tag
        .strip_prefix("macosx_")
        .and_then(|rest| rest.strip_suffix("_universal2"))
        .ok_or("invalid macOS wheel platform")?;
    Ok((tag, minimum.replace('_', ".")))
}

fn pack(from: &Path, tgz: &Path) -> Result {
    let root = root();
    let staged = root.join("target/staging/npm");
    fresh_dir(&staged)?;
    copy(from, &staged)?;
    let pack = root.join("target/staging/pack");
    fresh_dir(&pack)?;
    run(Command::new("pnpm").args(["pack", "--pack-destination"]).arg(&pack).current_dir(&staged))?;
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
    let version = version()?;
    let name = swift_archive_name(&version);
    let archive = match archive {
        Some(path) if path.is_dir() => path.join(&name),
        Some(path) => path.to_owned(),
        None => {
            let distribution = root().join(format!("dist/v{version}/{name}"));
            if distribution.is_file() { distribution } else { replay_staging("swift").join(&name) }
        }
    };
    if archive.file_name().and_then(|name| name.to_str()) != Some(&name) || !archive.is_file() {
        return Err(format!("{}: expected the Swift archive {name}", archive.display()));
    }
    let checksum = sha256(&archive)?;
    let path = root().join("Package.swift");
    let text = read(&path)?;
    let pinned = pin_swift(&text, &format!("{RELEASES}/v{version}/{name}"), &checksum)?;
    if check {
        if pinned != text {
            return Err(format!("Package.swift does not pin {} ({checksum})", archive.display()));
        }
        return Ok(());
    }
    write(&path, &pinned)?;
    println!("Package.swift pins {name} {checksum}");
    Ok(())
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

struct Replay {
    dir: PathBuf,
    inputs: Vec<PathBuf>,
    cases: Vec<corpus::Case>,
}

impl Replay {
    fn prepare(parent: &Path) -> Result<Self> {
        let dir = capture(Command::new("mktemp").arg("-d").arg(parent.join("gsx-replay.XXXXXXXX")))?;
        let mut replay = Self { dir: dir.into(), inputs: Vec::new(), cases: Vec::new() };
        let original = CORPUS.map(|file| root().join(file));
        let [projection, media, sizes, limits, ceilings] =
            ["projection", "media", "sizes", "limits", "ceilings"].map(|name| replay.dir.join(format!("{name}.jsonl")));
        corpus::projection(&original, &root().join(SELECTION), &projection)?;
        corpus::media(&media)?;
        corpus::sizes(&sizes)?;
        corpus::limits(&limits)?;
        corpus::ceilings(&ceilings)?;
        replay.inputs.extend(original);
        replay.inputs.extend([projection, media, sizes, limits, ceilings]);
        replay.cases = corpus::load(&replay.inputs)?;
        Ok(replay)
    }

    fn command(&self, program: impl AsRef<std::ffi::OsStr>) -> Command {
        let mut command = Command::new(program);
        command.env("TMPDIR", &self.dir);
        command
    }
}

impl Drop for Replay {
    fn drop(&mut self) {
        if let Err(error) = fs::remove_dir_all(&self.dir) {
            eprintln!("{}: {error}", self.dir.display());
        }
    }
}

fn check_npm(tgz: &Path, replay: &Replay) -> Result {
    let root = root();
    let consumer = replay.dir.join("npm");
    fresh_dir(&consumer)?;
    write(&consumer.join("package.json"), "{ \"private\": true, \"type\": \"module\" }\n")?;
    run(replay.command("pnpm").args(["add", "--offline", "--ignore-scripts"]).arg(tgz).current_dir(&consumer))?;
    check_wasm_budget(&consumer.join("node_modules/@meritt/gsx-wasm/gsx.wasm"))?;
    let npm = root.join("packages/npm");
    let tools = consumer.join("tools");
    for file in ["package.json", "pnpm-lock.yaml", "pnpm-workspace.yaml"] {
        copy(&npm.join(file), &tools.join(file))?;
    }
    let types = consumer.join("replay.ts");
    copy(&npm.join("test/replay.ts"), &types)?;
    run(replay.command("pnpm").args(["install", "--frozen-lockfile", "--ignore-scripts"]).current_dir(&tools))?;
    run(replay
        .command("pnpm")
        .args(["exec", "tsc", "--noEmit", "--strict", "--module", "nodenext", "--target", "esnext"])
        .arg(types)
        .current_dir(&tools))?;
    copy(&npm.join("test/browser.mjs"), &consumer.join("browser.mjs"))?;
    run(replay.command("node").arg("browser.mjs").current_dir(&consumer))?;
    copy(&npm.join("test/replay.mjs"), &consumer.join("replay.mjs"))?;
    let out = consumer.join("replay.jsonl");
    run(replay.command("node").arg("replay.mjs").arg(&out).args(&replay.inputs).current_dir(&consumer))?;
    corpus::compare("npm", &replay.cases, &out, false)
}

fn check_swift(zip: &Path, replay: &Replay) -> Result {
    let root = root();
    let consumer = replay.dir.join("swift");
    fresh_dir(&consumer)?;
    run(replay
        .command(python())
        .arg(root.join("xtask/package.py"))
        .arg("stage-swift-consumer")
        .arg(&root)
        .arg(zip)
        .arg(&consumer)
        .arg(root.join("packages/swift/Replay/main.swift")))?;
    run(replay.command("swift").arg("test").arg("--package-path").arg(consumer.join("gsx")))?;
    let app = consumer.join("app");
    let out = consumer.join("replay.jsonl");
    run(replay
        .command("swift")
        .args(["run", "-c", "release", "--package-path"])
        .arg(&app)
        .arg("App")
        .arg(&out)
        .args(&replay.inputs))?;
    corpus::compare("swift", &replay.cases, &out, true)
}

fn check_python(wheel: &Path, replay: &Replay) -> Result {
    let configured = python();
    let runtime = env::var_os("GSX_REPLAY_PYTHON").map_or_else(|| configured.clone(), PathBuf::from);
    let alternate = (runtime != configured).then_some(&configured);
    std::thread::scope(|scope| {
        let alternate =
            alternate.map(|runtime| scope.spawn(move || replay_python(wheel, replay, runtime, "python-alternate")));
        let primary = replay_python(wheel, replay, &runtime, "python");
        let alternate =
            alternate.map_or(Ok(()), |run| run.join().unwrap_or_else(|_| Err("Python replay panicked".into())));
        primary.and(alternate)
    })
}

fn replay_python(wheel: &Path, replay: &Replay, runtime: &Path, consumer: &str) -> Result {
    let root = root();
    let consumer = replay.dir.join(consumer);
    fresh_dir(&consumer)?;
    let venv = consumer.join("venv");
    run(replay.command(runtime).args(["-m", "venv"]).arg(&venv))?;
    let python = venv.join("bin/python");
    run(replay.command(&python).args(["-m", "pip", "install", "--quiet", "--no-index", "--no-deps"]).arg(wheel))?;
    copy(&root.join("packages/python/test/replay.py"), &consumer.join("replay.py"))?;
    let out = consumer.join("replay.jsonl");
    run(replay.command(&python).arg("-I").arg(consumer.join("replay.py")).arg(&out).args(&replay.inputs))?;
    corpus::compare(&format!("python ({})", runtime.display()), &replay.cases, &out, false)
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

fn gzip_size(path: &Path) -> Result<u64> {
    Ok(output(Command::new("gzip").arg("-9c").arg(path))?.len() as u64)
}

fn check_wasm_budget(path: &Path) -> Result {
    let size = gzip_size(path)?;
    println!("gsx.wasm: {size} bytes in gzip -9, budget {WASM_GZIP_BUDGET}");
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

fn bench(out: Option<&str>, wasm_build: bool) -> Result {
    let root = root();
    let out = if let Some(out) = out {
        env::current_dir().map_err(|e| e.to_string())?.join(out)
    } else {
        let commit = git(&["rev-parse", "--short=7", "HEAD"])?;
        let name = if wasm_build { "gsx-wasm" } else { "gsx" };
        root.join(format!("testdata/bench/baseline/{name}-{commit}.json"))
    };
    if wasm_build {
        let glue = wasm()?.join("gsx.js");
        run(Command::new("node").arg(root.join("packages/npm/test/bench.mjs")).arg(&glue).arg(&out))?;
    } else {
        run(cargo()
            .args(["bench", "-p", "gsx-core", "--bench", "parse", "--locked"])
            .env("CRITERION_HOME", root.join("target/criterion"))
            .env("GSX_BENCH_REPORT", &out))?;
    }
    run(Command::new("node").arg(root.join("tools/bench/summary.mjs")).arg(&out).arg(out.with_extension("md")))
}

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).parent().expect("xtask sits in the workspace root").to_path_buf()
}

fn build_dir() -> PathBuf {
    root().join(env::var_os("CARGO_TARGET_DIR").unwrap_or_else(|| "target".into()))
}

fn version() -> Result<String> {
    let text = capture(cargo().args(["metadata", "--format-version", "1", "--no-deps", "--locked"]))?;
    let metadata: Value = serde_json::from_str(&text).map_err(|e| format!("cargo metadata: {e}"))?;
    metadata["packages"]
        .as_array()
        .and_then(|packages| packages.iter().find(|p| p["name"] == "gsx-core"))
        .and_then(|p| p["version"].as_str())
        .map(str::to_owned)
        .ok_or_else(|| "cargo metadata has no gsx-core".to_owned())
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
