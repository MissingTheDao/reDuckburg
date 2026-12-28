//! The Windows program's version details, icon and manifest. Needs a windres (WINDRES, or x86_64-w64-mingw32-windres); without one the build goes on with a warning.
//! REDUCKBURG_VERSION sets the version, else the crate's.
use std::{env, fs, process::Command};

/// Windows takes a program for an installer whose name holds "setup", as our second one does. This says that it wants no more rights than the
/// player has, and that it knows Windows 10 and 11.
const MANIFEST: &str = r#"<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3">
    <security><requestedPrivileges><requestedExecutionLevel level="asInvoker" uiAccess="false"/></requestedPrivileges></security>
  </trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1">
    <application><supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/></application>
  </compatibility>
</assembly>
"#;

fn main() {
    for v in ["REDUCKBURG_VERSION", "WINDRES"] { println!("cargo:rerun-if-env-changed={v}"); }
    for f in ["build.rs", "assets/reduckburg.ico"] { println!("cargo:rerun-if-changed={f}"); }
    if env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") { return; }
    if let Err(e) = resource() { println!("cargo:warning=no version details in the Windows program: {e}"); }
}

fn resource() -> Result<(), String> {
    let version: String = env::var("REDUCKBURG_VERSION").ok().filter(|v| !v.trim().is_empty()).unwrap_or_else(|| env::var("CARGO_PKG_VERSION").unwrap_or_default())
        .chars().filter(|c| c.is_ascii_alphanumeric() || ".-+".contains(*c)).collect();
    let mut n: Vec<u16> = version.split('.').map(|p| p.chars().take_while(char::is_ascii_digit).collect::<String>().parse().unwrap_or(0)).collect();
    n.resize(4, 0);
    let num = n.iter().map(u16::to_string).collect::<Vec<_>>().join(",");
    let out = env::var("OUT_DIR").map_err(|e| e.to_string())?;
    fs::copy("assets/reduckburg.ico", format!("{out}/icon.ico")).map_err(|e| e.to_string())?;
    fs::write(format!("{out}/program.manifest"), MANIFEST).map_err(|e| e.to_string())?;
    let values: String = [("FileDescription", "reDuckburg"), ("FileVersion", &version), ("ProductName", "reDuckburg"), ("ProductVersion", &version),
        ("OriginalFilename", "reduckburg.exe"), ("InternalName", "reduckburg"), ("LegalCopyright", "MIT OR Apache-2.0")]
        .iter().map(|(k, v)| format!("VALUE \"{k}\", \"{v}\\0\"\n")).collect();
    fs::write(format!("{out}/version.rc"), format!("1 ICON \"icon.ico\"\n1 24 \"program.manifest\"\n1 VERSIONINFO\nFILEVERSION {num}\nPRODUCTVERSION {num}\nFILEOS 0x40004\nFILETYPE 0x1\nBEGIN\n\
        BLOCK \"StringFileInfo\"\nBEGIN\nBLOCK \"040904B0\"\nBEGIN\n{values}END\nEND\nBLOCK \"VarFileInfo\"\nBEGIN\nVALUE \"Translation\", 0x409, 1200\nEND\nEND\n"))
        .map_err(|e| e.to_string())?;
    let windres = env::var("WINDRES").unwrap_or_else(|_| "x86_64-w64-mingw32-windres".into());
    let st = Command::new(&windres).current_dir(&out).args(["version.rc", "-O", "coff", "-o", "version.o"]).status().map_err(|e| format!("{windres}: {e}"))?;
    if !st.success() { return Err(format!("{windres}: {st}")); }
    println!("cargo:rustc-link-arg-bins={out}/version.o");
    Ok(())
}
