//! The version resource: what Windows says this executable is.
//!
//! Without one the Details tab of the file properties is blank, Task Manager
//! falls back to the file name, a pinned shortcut is named `gdeck-ui`, and
//! the Application event log records a fault against "gdeck-ui.exe version
//! 0.0.0.0". The release workflow stamps the version into the manifest at tag
//! time, and until now there was nowhere for that stamp to land.
//!
//! Written by hand for the same reason the icon is: the format is documented,
//! and writing it here keeps `rc.exe` and another dependency out of the build.
//! `build.rs` pulls this in with `#[path]`, and `tests/version_resource.rs`
//! reads the bytes back the way `VerQueryValue` walks them.
//!
//! Format reference: VS_VERSIONINFO, StringFileInfo, StringTable, String,
//! VarFileInfo, Var and VS_FIXEDFILEINFO, as documented by Microsoft.

/// What the resource says about a build.
pub struct Details<'a> {
    /// The four numbers Windows compares when it is asked which build is
    /// newer. A release of 0.1.6 is `[0, 1, 6, 0]`.
    pub version: [u16; 4],
    /// The version as people write it, which is what the tag says.
    pub release: &'a str,
    pub company: &'a str,
    /// Task Manager shows this in place of the file name once it is set.
    pub description: &'a str,
    pub internal_name: &'a str,
    pub original_filename: &'a str,
    pub product: &'a str,
    pub copyright: &'a str,
}

/// US English, and the code page every string in here is written in. 0x04B0
/// is 1200, which is UTF-16, so the pair has to agree with the bytes below.
const LANGUAGE: u16 = 0x0409;
const UNICODE_CODE_PAGE: u16 = 0x04B0;

/// What Windows looks for at the top of VS_FIXEDFILEINFO. Miss it and the
/// whole block is ignored in silence.
const FIXED_SIGNATURE: u32 = 0xFEEF_04BD;

/// The version of the struct's own layout, not of the product.
const FIXED_LAYOUT: u32 = 0x0001_0000;

/// Every flag in dwFileFlags is meaningful, and none of them is set: this is
/// not a debug, patched or prerelease build as Windows means those words.
const ALL_FLAGS_MEANINGFUL: u32 = 0x0000_003F;

const VOS_NT_WINDOWS32: u32 = 0x0004_0004;
const VFT_APP: u32 = 0x0000_0001;

/// A node's value, which is counted differently depending on what it is.
enum Value<'a> {
    /// A string, counted in UTF-16 characters with the terminating null
    /// included. The one place this format does not count bytes.
    Text(&'a str),
    /// Raw bytes, counted in bytes.
    Binary(&'a [u8]),
    /// Nothing. Still marked as text, which is what the nodes that only
    /// carry children are written as.
    Empty,
}

/// Build the whole VS_VERSIONINFO block.
pub fn version_info(details: &Details) -> Vec<u8> {
    let file_version = format!(
        "{}.{}.{}.{}",
        details.version[0], details.version[1], details.version[2], details.version[3]
    );

    // Alphabetical, which is the order rc.exe writes them in. Nothing reads
    // them in order, but a diff against a real resource is easier this way.
    let pairs: [(&str, &str); 8] = [
        ("CompanyName", details.company),
        ("FileDescription", details.description),
        ("FileVersion", &file_version),
        ("InternalName", details.internal_name),
        ("LegalCopyright", details.copyright),
        ("OriginalFilename", details.original_filename),
        ("ProductName", details.product),
        ("ProductVersion", details.release),
    ];
    let strings: Vec<Vec<u8>> = pairs
        .iter()
        .map(|(key, value)| node(key, Value::Text(value), &[]))
        .collect();

    // The table is named after the pair it holds, as eight hex digits.
    let table = node(
        &format!("{LANGUAGE:04X}{UNICODE_CODE_PAGE:04X}"),
        Value::Empty,
        &strings,
    );
    let string_file_info = node("StringFileInfo", Value::Empty, &[table]);

    let mut translation = Vec::new();
    translation.extend_from_slice(&LANGUAGE.to_le_bytes());
    translation.extend_from_slice(&UNICODE_CODE_PAGE.to_le_bytes());
    let var_file_info = node(
        "VarFileInfo",
        Value::Empty,
        &[node("Translation", Value::Binary(&translation), &[])],
    );

    node(
        "VS_VERSION_INFO",
        Value::Binary(&fixed_file_info(details.version)),
        &[string_file_info, var_file_info],
    )
}

/// One node: a header, a key, an optional value, then its children. Every
/// part is padded to a four byte boundary, which is what makes the whole
/// thing walkable without knowing any of the keys in advance.
fn node(key: &str, value: Value, children: &[Vec<u8>]) -> Vec<u8> {
    let (value_length, kind, bytes) = match value {
        Value::Text(text) => {
            let encoded = utf16z(text);
            ((encoded.len() / 2) as u16, 1u16, encoded)
        }
        Value::Binary(raw) => (raw.len() as u16, 0u16, raw.to_vec()),
        Value::Empty => (0, 1, Vec::new()),
    };

    let mut out = Vec::new();
    out.extend_from_slice(&0u16.to_le_bytes()); // wLength, written at the end
    out.extend_from_slice(&value_length.to_le_bytes());
    out.extend_from_slice(&kind.to_le_bytes());
    out.extend_from_slice(&utf16z(key));
    pad(&mut out);
    out.extend_from_slice(&bytes);
    pad(&mut out);
    for child in children {
        out.extend_from_slice(child);
        pad(&mut out);
    }

    let length = out.len() as u16;
    out[0..2].copy_from_slice(&length.to_le_bytes());
    out
}

/// The fixed header, thirteen numbers Windows can compare without reading a
/// single string.
fn fixed_file_info(version: [u16; 4]) -> Vec<u8> {
    let most = (u32::from(version[0]) << 16) | u32::from(version[1]);
    let least = (u32::from(version[2]) << 16) | u32::from(version[3]);

    let mut out = Vec::new();
    for field in [
        FIXED_SIGNATURE,
        FIXED_LAYOUT,
        most,
        least,
        most,  // the product version, which here is the file version
        least, // for the same reason: one binary, one number
        ALL_FLAGS_MEANINGFUL,
        0, // none of them set
        VOS_NT_WINDOWS32,
        VFT_APP,
        0, // an application has no subtype
        0, // no build date, which is what nearly everything writes
        0,
    ] {
        out.extend_from_slice(&field.to_le_bytes());
    }
    out
}

/// UTF-16, little endian, null terminated, as every string in here is.
fn utf16z(text: &str) -> Vec<u8> {
    let mut out = Vec::new();
    for unit in text.encode_utf16().chain(core::iter::once(0)) {
        out.extend_from_slice(&unit.to_le_bytes());
    }
    out
}

fn pad(out: &mut Vec<u8>) {
    while out.len() % 4 != 0 {
        out.push(0);
    }
}
