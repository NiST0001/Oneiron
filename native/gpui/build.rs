// Windows release media are built on Windows with the SDK resource compiler.
#[cfg(windows)]
fn main() {
    use image::{ExtendedColorType, codecs::ico::{IcoEncoder, IcoFrame}, imageops::FilterType};
    use std::{env, fs, path::PathBuf};

    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed=icons/lily.png");
    println!("cargo:rerun-if-changed=../../package.json");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    let app: serde_json::Value = serde_json::from_str(include_str!("../../package.json")).unwrap();
    let version = app["version"].as_str().unwrap();
    let numbers = version.split(['-', '+']).next().unwrap().replace('.', ",");
    let lily = image::open("icons/lily.png").unwrap();
    let frames = [16, 20, 24, 32, 40, 48, 64, 128, 256].map(|size| {
        let rgba = lily.resize_exact(size, size, FilterType::Lanczos3).into_rgba8();
        IcoFrame::as_png(&rgba, size, size, ExtendedColorType::Rgba8).unwrap()
    });
    IcoEncoder::new(fs::File::create(out.join("oneiron.ico")).unwrap()).encode_images(&frames).unwrap();

    // Win32 GPUI loads the application's icon from group resource 1.
    let resource = out.join("oneiron.rc");
    fs::write(&resource, format!(r#"
1 ICON "oneiron.ico"
1 VERSIONINFO
FILEVERSION {numbers},0
PRODUCTVERSION {numbers},0
FILEOS 0x40004
FILETYPE 1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "NiST0001\0"
      VALUE "FileDescription", "Oneiron\0"
      VALUE "FileVersion", "{version}\0"
      VALUE "InternalName", "oneiron\0"
      VALUE "OriginalFilename", "oneiron.exe\0"
      VALUE "ProductName", "Oneiron\0"
      VALUE "ProductVersion", "{version}\0"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#)).unwrap();
    embed_resource::compile_for(resource, ["oneiron"], embed_resource::ParamsIncludeDirs([out]))
        .manifest_required().unwrap();
}

#[cfg(not(windows))]
fn main() {
    println!("cargo:rerun-if-changed=build.rs");
}
