mod apk_builder;
mod templates;
mod toolchain;

use apk_builder::{build_apk, BuildOptions};
use asar_core::{analyze_dir, inspect_asar, pack_asar, resolve_input, stage_input, CapabilityStatus};
use clap::{Parser, Subcommand};
use std::path::PathBuf;
use std::process;
use std::time::{SystemTime, UNIX_EPOCH};
use toolchain::{find_runtime_so, Toolchain};

#[derive(Parser)]
#[command(
    name = "electron2apk",
    version,
    about = "Lightweight Rust-powered Electron compatibility runtime and Android APK compiler"
)]
struct Cli {
    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Verify Java, Android SDK build-tools, Rust runtime .so, and ADB devices
    Doctor,
    /// Inspect an .asar, .dmg, .zip, .app, or Electron folder and estimate Android compatibility
    Inspect {
        /// Path to app.asar, MyApp.dmg, MyApp.zip, MyApp.app, or unpacked Electron folder
        input: PathBuf,
    },
    /// Pack an Electron project directory into an .asar archive
    PackAsar {
        /// Source directory containing package.json
        dir: PathBuf,
        /// Output .asar path
        #[arg(short, long)]
        output: PathBuf,
    },
    /// Compile an Electron app into a signed, 16KB-aligned arm64-v8a Android APK
    Build {
        /// Path to app.asar, MyApp.dmg, MyApp.zip, MyApp.app, or Electron directory
        input: PathBuf,
        /// Output .apk path
        #[arg(short, long)]
        output: PathBuf,
        /// Android applicationId / package name (e.g. dev.kirowin.voltpad)
        #[arg(long)]
        package: Option<String>,
        /// Display name on Android launcher
        #[arg(long)]
        name: Option<String>,
        /// Explicit path to libelectron2apk_rt.so
        #[arg(long)]
        runtime_so: Option<PathBuf>,
        /// Disable long-press right-click mobile touch adaptation
        #[arg(long)]
        no_mobile_adapt: bool,
        /// Install APK onto connected ADB device after building
        #[arg(long)]
        install: bool,
        /// Launch app on connected ADB device after installing
        #[arg(long)]
        run: bool,
        /// ADB device serial (e.g. 192.168.1.38:38937)
        #[arg(long)]
        device: Option<String>,
    },
}

fn fmt_bytes(b: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    const KB: f64 = 1024.0;
    if b as f64 >= MB {
        format!("{:.2} MB", b as f64 / MB)
    } else if b as f64 >= KB {
        format!("{:.1} KB", b as f64 / KB)
    } else {
        format!("{b} B")
    }
}

fn cmd_doctor() -> Result<(), String> {
    println!("electron2apk doctor");
    println!("-------------------");
    let tc = Toolchain::discover()?;
    println!("  [OK] JAVA_HOME     : {}", tc.java_home.display());
    println!("  [OK] android.jar   : {}", tc.android_jar.display());
    println!("  [OK] build-tools   : {}", tc.build_tools_dir.display());
    println!(
        "  [OK] NDK/Sysroot   : {}",
        tc.ndk_clang
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_else(|| "Not found (only needed to recompile android-rt)".into())
    );
    match find_runtime_so(None) {
        Ok(so) => {
            let sz = std::fs::metadata(&so).map(|m| m.len()).unwrap_or(0);
            println!("  [OK] runtime .so   : {} ({})", so.display(), fmt_bytes(sz));
        }
        Err(e) => println!("  [WARN] runtime .so : {e}"),
    }
    if let Some(ref adb) = tc.adb {
        println!("  [OK] adb           : {}", adb.display());
        if let Ok(out) = tc.command(adb).args(["devices", "-l"]).output() {
            for line in String::from_utf8_lossy(&out.stdout).lines().skip(1) {
                let l = line.trim();
                if !l.is_empty() {
                    println!("       device        : {l}");
                }
            }
        }
    } else {
        println!("  [WARN] adb         : not found");
    }
    Ok(())
}

fn cmd_inspect(input: &PathBuf) -> Result<(), String> {
    let (kind, resolved, _bundle_bytes) =
        resolve_input(input).map_err(|e| format!("Inspect error: {e}"))?;

    let stage_dir = std::env::temp_dir().join(format!(
        "electron2apk-inspect-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(1)
    ));

    let staged = stage_input(input, &stage_dir).map_err(|e| format!("Stage error: {e}"))?;
    let m = &staged.manifest;
    let compat = &m.compatibility;

    println!("electron2apk inspect");
    println!("--------------------");
    println!("  Input         : {} ({:?})", input.display(), kind);
    println!("  Resolved      : {}", resolved.display());
    println!("  App Name      : {} (v{})", m.product_name, m.version);
    println!("  Main Script   : {}", m.main_script);
    println!(
        "  Preload       : {}",
        m.preload_script.as_deref().unwrap_or("(none detected)")
    );
    println!("  Entry HTML    : {}", m.entry_html);
    println!("  Files         : {} ({})", m.files_count, fmt_bytes(m.payload_bytes));
    if let (Some(total), Some(saved), Some(pct)) = (m.bundle_bytes, m.bloat_bytes, m.bloat_percent)
    {
        println!(
            "  Desktop Size  : {}  ->  Stripped Chromium/Electron bloat: {} ({:.1}% saved)",
            fmt_bytes(total),
            fmt_bytes(saved),
            pct
        );
    } else if resolved.is_file() {
        if let Ok(info) = inspect_asar(&resolved) {
            println!("  ASAR Archive  : {}", fmt_bytes(info.archive_size));
        }
    }

    println!("\nCompatibility Estimate: {}%", compat.score_percent);
    println!(
        "  {} supported, {} adapter-replaced, {} unsupported/manual (estimated statically)",
        compat.supported_count, compat.adapter_count, compat.unsupported_count
    );
    println!(
        "  Specialized Runtime Capabilities: [{}]",
        compat.active_capabilities.join(", ")
    );

    if !compat.items.is_empty() {
        println!("\n  Capability Breakdown:");
        for item in &compat.items {
            let tag = match item.status {
                CapabilityStatus::Supported => "SUPPORTED  ",
                CapabilityStatus::AdapterProvided => "ADAPTER    ",
                CapabilityStatus::Unsupported => "UNSUPPORTED",
            };
            println!(
                "    [{tag}] {:<24} ({:<18}) — {}",
                item.name, item.category, item.note
            );
        }
    }

    let _ = std::fs::remove_dir_all(&stage_dir);
    let _ = analyze_dir;
    Ok(())
}

fn main() {
    let cli = Cli::parse();
    let res = match cli.command {
        Commands::Doctor => cmd_doctor(),
        Commands::Inspect { input } => cmd_inspect(&input),
        Commands::PackAsar { dir, output } => pack_asar(&dir, &output)
            .map(|info| {
                println!(
                    "Packed {} files ({}) -> {} ({})",
                    info.entries.len(),
                    fmt_bytes(info.total_payload_bytes),
                    output.display(),
                    fmt_bytes(info.archive_size)
                );
            })
            .map_err(|e| format!("pack-asar failed: {e}")),
        Commands::Build {
            input,
            output,
            package,
            name,
            runtime_so,
            no_mobile_adapt,
            install,
            run,
            device,
        } => Toolchain::discover().and_then(|tc| {
            let report = build_apk(
                &tc,
                &BuildOptions {
                    input,
                    output,
                    package_id: package,
                    app_name: name,
                    runtime_so,
                    mobile_adapt: !no_mobile_adapt,
                    install,
                    run,
                    device,
                },
            )?;
            println!("Built Android APK successfully!");
            println!("  Package ID   : {}", report.package_id);
            println!("  App Title    : {}", report.manifest.window_title);
            println!(
                "  Compat Score : {}% (capabilities: [{}])",
                report.manifest.compatibility.score_percent,
                report.manifest.compatibility.active_capabilities.join(", ")
            );
            println!("  Output APK   : {}", report.output_apk.display());
            println!(
                "  APK Size     : {} (Rust runtime .so: {})",
                fmt_bytes(report.apk_bytes),
                fmt_bytes(report.runtime_so_bytes)
            );
            println!("  Build Time   : {} ms (zero-Gradle)", report.elapsed_ms);
            Ok(())
        }),
    };

    if let Err(err) = res {
        eprintln!("Error: {err}");
        process::exit(1);
    }
}
