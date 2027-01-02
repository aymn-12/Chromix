use std::path::{Path, PathBuf};
use std::process::Command;

fn main() {
    let config = slint_build::CompilerConfiguration::new()
        .with_style("fluent-dark".into())
        .with_edition((1, 19));
    slint_build::compile_with_config("ui/app.slint", config)
        .expect("failed to compile the Slint UI");

    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        embed_windows_resources();
    }
}

fn find_rc_exe() -> Option<PathBuf> {
    if let Ok(output) = Command::new("where.exe").arg("rc.exe").output()
        && output.status.success()
        && let Some(first) = String::from_utf8_lossy(&output.stdout).lines().next()
    {
        let candidate = PathBuf::from(first.trim());
        if candidate.is_file() {
            return Some(candidate);
        }
    }

    let kits_bin = Path::new(r"C:\Program Files (x86)\Windows Kits\10\bin");
    let entries = std::fs::read_dir(kits_bin).ok()?;
    let mut versions: Vec<PathBuf> = entries
        .flatten()
        .map(|entry| entry.path().join("x64").join("rc.exe"))
        .filter(|path| path.is_file())
        .collect();
    versions.sort();
    versions.pop()
}

fn embed_windows_resources() {
    let manifest_dir = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let ico_path = manifest_dir
        .join("..")
        .join("..")
        .join("assets")
        .join("logos")
        .join("chromix-icon.ico");
    println!("cargo:rerun-if-changed={}", ico_path.display());

    let ico_abs = match ico_path.canonicalize() {
        Ok(p) => {
            // Strip Windows verbatim prefix `\\?\` because rc.exe rejects it.
            let s = p.to_string_lossy();
            let stripped = s.strip_prefix(r"\\?\").unwrap_or(&s);
            PathBuf::from(stripped)
        }
        Err(err) => {
            println!("cargo:warning=Could not locate chromix-icon.ico: {err}");
            return;
        }
    };

    let Some(rc_exe) = find_rc_exe() else {
        println!("cargo:warning=Windows SDK rc.exe not found; skipping exe icon embedding");
        return;
    };

    let out_dir = PathBuf::from(std::env::var("OUT_DIR").unwrap());
    let rc_file = out_dir.join("app.rc");
    let res_file = out_dir.join("app.res");

    let pkg_version = std::env::var("CARGO_PKG_VERSION").unwrap_or_else(|_| "1.0.0".to_string());
    let mut parts = pkg_version
        .split('.')
        .map(|p| p.parse::<u32>().unwrap_or(0));
    let (v_major, v_minor, v_patch) = (
        parts.next().unwrap_or(1),
        parts.next().unwrap_or(0),
        parts.next().unwrap_or(0),
    );
    let file_ver_csv = format!("{v_major},{v_minor},{v_patch},0");

    let ico_rc_path = ico_abs.to_string_lossy().replace('\\', "/");
    let rc_content = format!(
        r#"1 ICON "{ico_rc_path}"

1 VERSIONINFO
FILEVERSION {file_ver_csv}
PRODUCTVERSION {file_ver_csv}
FILEFLAGSMASK 0x3fL
FILEFLAGS 0x0L
FILEOS 0x40004L
FILETYPE 0x1L
FILESUBTYPE 0x0L
BEGIN
    BLOCK "StringFileInfo"
    BEGIN
        BLOCK "040904B0"
        BEGIN
            VALUE "CompanyName", "Chromix Contributors\0"
            VALUE "FileDescription", "Chromix - Open-Source RGB Controller\0"
            VALUE "FileVersion", "{pkg_version}\0"
            VALUE "InternalName", "chromix\0"
            VALUE "LegalCopyright", "MIT License\0"
            VALUE "OriginalFilename", "chromix.exe\0"
            VALUE "ProductName", "Chromix\0"
            VALUE "ProductVersion", "{pkg_version}\0"
        END
    END
    BLOCK "VarFileInfo"
    BEGIN
        VALUE "Translation", 0x0409, 1200
    END
END
"#
    );
    std::fs::write(&rc_file, rc_content).expect("failed to write app.rc");

    let status = Command::new(&rc_exe)
        .args(["/nologo", "/fo"])
        .arg(&res_file)
        .arg(&rc_file)
        .status()
        .expect("failed to invoke rc.exe");

    if !status.success() {
        panic!("rc.exe failed with status {status} while compiling app.rc");
    }

    println!("cargo:rustc-link-arg-bin=chromix={}", res_file.display());
}
