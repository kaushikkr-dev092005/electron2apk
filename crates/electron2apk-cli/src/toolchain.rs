use std::env;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

#[allow(dead_code)]
#[derive(Debug, Clone)]
pub struct Toolchain {
    pub java_home: PathBuf,
    pub java: PathBuf,
    pub javac: PathBuf,
    pub keytool: PathBuf,
    pub sdk_root: PathBuf,
    pub android_jar: PathBuf,
    pub build_tools_dir: PathBuf,
    pub aapt2: PathBuf,
    pub d8: PathBuf,
    pub zipalign: PathBuf,
    pub apksigner: PathBuf,
    pub adb: Option<PathBuf>,
    pub ndk_clang: Option<PathBuf>,
}

fn valid_java_home(dir: &Path) -> bool {
    dir.join("bin/java").is_file() && dir.join("bin/javac").is_file()
}

pub fn resolve_java_home() -> Result<PathBuf, String> {
    if let Ok(jh) = env::var("JAVA_HOME") {
        let p = PathBuf::from(jh);
        if valid_java_home(&p) {
            return Ok(p);
        }
    }

    if let Ok(out) = Command::new("/usr/libexec/java_home").output() {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
            let p = PathBuf::from(s);
            if valid_java_home(&p) {
                return Ok(p);
            }
        }
    }

    for candidate in [
        "/opt/homebrew/opt/openjdk/libexec/openjdk.jdk/Contents/Home",
        "/usr/local/opt/openjdk/libexec/openjdk.jdk/Contents/Home",
    ] {
        let p = PathBuf::from(candidate);
        if valid_java_home(&p) {
            return Ok(p);
        }
    }

    Err("Could not locate a valid JDK (javac/java). Install OpenJDK or set JAVA_HOME.".into())
}

fn find_sdk_root() -> Result<PathBuf, String> {
    let mut candidates = Vec::new();
    for var in ["ANDROID_HOME", "ANDROID_SDK_ROOT"] {
        if let Ok(v) = env::var(var) {
            candidates.push(PathBuf::from(v));
        }
    }
    candidates.push(PathBuf::from("/opt/homebrew/share/android-commandlinetools"));
    if let Ok(home) = env::var("HOME") {
        candidates.push(PathBuf::from(home).join("Library/Android/sdk"));
    }

    for c in candidates {
        if c.join("platforms").is_dir() && c.join("build-tools").is_dir() {
            return Ok(c);
        }
    }
    Err("Could not locate Android SDK root (with platforms/ and build-tools/).".into())
}

fn pick_highest_subdir(parent: &Path) -> Option<PathBuf> {
    let mut dirs: Vec<(String, PathBuf)> = fs::read_dir(parent)
        .ok()?
        .filter_map(Result::ok)
        .filter(|e| e.file_type().map(|t| t.is_dir()).unwrap_or(false))
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .collect();
    dirs.sort_by(|a, b| b.0.cmp(&a.0));
    dirs.into_iter().map(|(_, p)| p).next()
}

fn find_ndk_clang(sdk_root: &Path) -> Option<PathBuf> {
    let ndk_root = sdk_root.join("ndk");
    let mut search_roots = Vec::new();
    if ndk_root.is_dir() {
        search_roots.push(ndk_root);
    }
    if let Ok(home) = env::var("HOME") {
        let alt = PathBuf::from(home).join("Library/Android/sdk/ndk");
        if alt.is_dir() {
            search_roots.push(alt);
        }
    }

    for root in search_roots {
        if let Some(ver_dir) = pick_highest_subdir(&root) {
            let prebuilt = ver_dir.join("toolchains/llvm/prebuilt");
            if let Ok(entries) = fs::read_dir(&prebuilt) {
                for e in entries.filter_map(Result::ok) {
                    let bin_dir = e.path().join("bin");
                    for api in [28, 29, 30, 31, 33, 34, 35, 26] {
                        let clang = bin_dir.join(format!("aarch64-linux-android{api}-clang"));
                        if clang.is_file() {
                            return Some(clang);
                        }
                    }
                }
            }
        }
    }
    None
}

impl Toolchain {
    pub fn discover() -> Result<Self, String> {
        let java_home = resolve_java_home()?;
        let java = java_home.join("bin/java");
        let javac = java_home.join("bin/javac");
        let keytool = java_home.join("bin/keytool");

        let sdk_root = find_sdk_root()?;

        let platform_dir = sdk_root.join("platforms/android-34");
        let android_jar = if platform_dir.join("android.jar").is_file() {
            platform_dir.join("android.jar")
        } else {
            pick_highest_subdir(&sdk_root.join("platforms"))
                .map(|p| p.join("android.jar"))
                .filter(|p| p.is_file())
                .ok_or_else(|| "No android.jar found in Android SDK platforms/".to_string())?
        };

        let build_tools_dir = pick_highest_subdir(&sdk_root.join("build-tools"))
            .ok_or_else(|| "No Android build-tools found".to_string())?;

        let aapt2 = build_tools_dir.join("aapt2");
        let d8 = build_tools_dir.join("d8");
        let zipalign = build_tools_dir.join("zipalign");
        let apksigner = build_tools_dir.join("apksigner");

        for (name, path) in [
            ("aapt2", &aapt2),
            ("d8", &d8),
            ("zipalign", &zipalign),
            ("apksigner", &apksigner),
        ] {
            if !path.is_file() {
                return Err(format!("Missing {name} at {}", path.display()));
            }
        }

        let adb_candidate = sdk_root.join("platform-tools/adb");
        let adb = if adb_candidate.is_file() {
            Some(adb_candidate)
        } else {
            None
        };

        let ndk_clang = find_ndk_clang(&sdk_root).or_else(|| {
            let micro = PathBuf::from(".android-sysroot/lib64/libc.so");
            if micro.is_file() {
                Some(micro)
            } else {
                None
            }
        });

        Ok(Self {
            java_home,
            java,
            javac,
            keytool,
            sdk_root,
            android_jar,
            build_tools_dir,
            aapt2,
            d8,
            zipalign,
            apksigner,
            adb,
            ndk_clang,
        })
    }

    pub fn command(&self, program: &Path) -> Command {
        let mut cmd = Command::new(program);
        cmd.env("JAVA_HOME", &self.java_home);
        cmd
    }
}

pub fn find_runtime_so(explicit: Option<&Path>) -> Result<PathBuf, String> {
    if let Some(p) = explicit {
        if p.is_file() {
            return Ok(p.to_path_buf());
        }
        return Err(format!("Specified runtime .so not found: {}", p.display()));
    }

    if let Ok(env_p) = env::var("ELECTRON2APK_RT_SO") {
        let p = PathBuf::from(env_p);
        if p.is_file() {
            return Ok(p);
        }
    }

    let mut candidates = vec![
        PathBuf::from("target/aarch64-linux-android/release/libelectron2apk_rt.so"),
        PathBuf::from("target/aarch64-linux-android/debug/libelectron2apk_rt.so"),
    ];

    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("libelectron2apk_rt.so"));
            candidates.push(dir.join("../aarch64-linux-android/release/libelectron2apk_rt.so"));
            candidates.push(dir.join("../../aarch64-linux-android/release/libelectron2apk_rt.so"));
        }
    }

    if let Ok(home) = env::var("HOME") {
        candidates.push(PathBuf::from(home).join(".electron2apk/libelectron2apk_rt.so"));
    }

    for c in &candidates {
        if c.is_file() {
            return Ok(c.clone());
        }
    }

    Err("Could not locate libelectron2apk_rt.so. Build it with:\n  cargo build --release -p android-rt --target aarch64-linux-android".into())
}

pub fn ensure_debug_keystore(tc: &Toolchain) -> Result<PathBuf, String> {
    let home = env::var("HOME").map_err(|_| "HOME env var not set".to_string())?;
    let dir = PathBuf::from(home).join(".electron2apk");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let ks = dir.join("debug.keystore");
    if ks.is_file() {
        return Ok(ks);
    }

    let out = tc
        .command(&tc.keytool)
        .args([
            "-genkeypair",
            "-v",
            "-keystore",
            ks.to_str().unwrap(),
            "-alias",
            "androiddebugkey",
            "-keyalg",
            "RSA",
            "-keysize",
            "2048",
            "-validity",
            "10000",
            "-storepass",
            "android",
            "-keypass",
            "android",
            "-dname",
            "CN=Electron2Apk Debug,O=Electron2Apk,C=US",
        ])
        .output()
        .map_err(|e| format!("Failed running keytool: {e}"))?;

    if !out.status.success() {
        return Err(format!(
            "keytool failed: {}",
            String::from_utf8_lossy(&out.stderr)
        ));
    }
    Ok(ks)
}
