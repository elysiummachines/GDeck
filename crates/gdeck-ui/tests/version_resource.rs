//! The version block, read back the way Windows reads it.
//!
//! `VerQueryValue` walks this structure without being told any of the keys
//! in advance: every node says how long it is, and every part is aligned to
//! four bytes. A parser that can walk it is therefore the real test. One
//! wrong length and Windows ignores the whole block in silence, which is
//! exactly the failure this resource exists to end.

#[path = "../src/versioninfo.rs"]
mod versioninfo;

use versioninfo::{version_info, Details};

fn sample() -> Details<'static> {
    Details {
        version: [1, 2, 3, 4],
        release: "1.2.3",
        company: "Elysium Machines",
        description: "G Deck",
        internal_name: "gdeck-ui",
        original_filename: "gdeck-ui.exe",
        product: "G Deck",
        copyright: "Copyright (c) 2026 Elysium Machines",
    }
}

struct Node {
    key: String,
    /// 1 for a string, 0 for raw bytes.
    kind: u16,
    /// As written: characters for a string, bytes for anything else.
    value_length: u16,
    value: Vec<u8>,
    length: usize,
    children: Vec<Node>,
}

impl Node {
    fn child(&self, key: &str) -> &Node {
        self.children
            .iter()
            .find(|child| child.key == key)
            .unwrap_or_else(|| panic!("no child named {key}"))
    }

    fn text(&self) -> String {
        let units: Vec<u16> = self
            .value
            .chunks_exact(2)
            .map(|pair| u16::from_le_bytes([pair[0], pair[1]]))
            .take_while(|unit| *unit != 0)
            .collect();
        String::from_utf16(&units).expect("a value is valid utf16")
    }

    fn every_node(&self, visit: &mut impl FnMut(&Node)) {
        visit(self);
        for child in &self.children {
            child.every_node(visit);
        }
    }
}

fn round_up(at: usize) -> usize {
    at.div_ceil(4) * 4
}

fn parse(bytes: &[u8]) -> Node {
    let length = u16::from_le_bytes([bytes[0], bytes[1]]) as usize;
    let value_length = u16::from_le_bytes([bytes[2], bytes[3]]);
    let kind = u16::from_le_bytes([bytes[4], bytes[5]]);

    let mut at = 6;
    let mut units = Vec::new();
    loop {
        let unit = u16::from_le_bytes([bytes[at], bytes[at + 1]]);
        at += 2;
        if unit == 0 {
            break;
        }
        units.push(unit);
    }
    let key = String::from_utf16(&units).expect("a key is valid utf16");

    at = round_up(at);
    let counted = if kind == 1 {
        usize::from(value_length) * 2
    } else {
        usize::from(value_length)
    };
    let value = bytes[at..at + counted].to_vec();
    at = round_up(at + counted);

    let mut children = Vec::new();
    while at < length {
        let child = parse(&bytes[at..length]);
        at = round_up(at + child.length);
        children.push(child);
    }

    Node {
        key,
        kind,
        value_length,
        value,
        length,
        children,
    }
}

#[test]
fn the_block_is_one_node_covering_every_byte() {
    let bytes = version_info(&sample());
    let root = parse(&bytes);
    assert_eq!(root.key, "VS_VERSION_INFO");
    assert_eq!(
        root.length,
        bytes.len(),
        "the root length has to cover the whole resource"
    );
}

#[test]
fn every_node_is_a_whole_number_of_four_byte_words() {
    let bytes = version_info(&sample());
    parse(&bytes).every_node(&mut |node| {
        assert_eq!(
            node.length % 4,
            0,
            "{} is {} bytes, which leaves the next node unaligned",
            node.key,
            node.length
        );
    });
}

#[test]
fn the_fixed_header_carries_the_numbers_windows_compares() {
    let root = parse(&version_info(&sample()));
    assert_eq!(root.kind, 0, "the fixed header is bytes, not text");
    assert_eq!(root.value.len(), 52, "VS_FIXEDFILEINFO is 52 bytes");

    let word = |at: usize| u32::from_le_bytes(root.value[at..at + 4].try_into().unwrap());
    assert_eq!(word(0), 0xFEEF_04BD, "the signature Windows looks for");
    // 1.2.3.4 packs two numbers to a word, high half first.
    assert_eq!(word(8), 0x0001_0002, "file version, major and minor");
    assert_eq!(word(12), 0x0003_0004, "file version, patch and build");
    assert_eq!(word(16), 0x0001_0002, "product version, major and minor");
    assert_eq!(word(20), 0x0003_0004, "product version, patch and build");
}

#[test]
fn the_strings_are_where_verqueryvalue_looks_for_them() {
    let root = parse(&version_info(&sample()));
    let table = root.child("StringFileInfo").child("040904B0");

    let found: Vec<(String, String)> = table
        .children
        .iter()
        .map(|child| (child.key.clone(), child.text()))
        .collect();

    let expected = [
        ("CompanyName", "Elysium Machines"),
        ("FileDescription", "G Deck"),
        ("FileVersion", "1.2.3.4"),
        ("InternalName", "gdeck-ui"),
        ("LegalCopyright", "Copyright (c) 2026 Elysium Machines"),
        ("OriginalFilename", "gdeck-ui.exe"),
        ("ProductName", "G Deck"),
        ("ProductVersion", "1.2.3"),
    ];
    for (key, value) in expected {
        let got = found
            .iter()
            .find(|(name, _)| name == key)
            .unwrap_or_else(|| panic!("{key} is missing"));
        assert_eq!(got.1, value, "{key}");
    }
    assert_eq!(found.len(), expected.len(), "nothing extra in the table");
}

#[test]
fn the_four_part_file_version_comes_from_the_numbers_and_the_plain_one_from_the_tag() {
    // The release is what the tag says and what the changelog heading says.
    // The four part number is the one Windows compares, and it needs a
    // fourth field that a semantic version does not have.
    let root = parse(&version_info(&sample()));
    let table = root.child("StringFileInfo").child("040904B0");
    assert_eq!(table.child("FileVersion").text(), "1.2.3.4");
    assert_eq!(table.child("ProductVersion").text(), "1.2.3");
}

#[test]
fn a_string_is_counted_in_characters_and_bytes_are_counted_in_bytes() {
    let root = parse(&version_info(&sample()));
    let table = root.child("StringFileInfo").child("040904B0");

    let product = table.child("ProductName");
    assert_eq!(product.kind, 1);
    // "G Deck" is six characters and the null makes seven.
    assert_eq!(product.value_length, 7);

    let translation = root.child("VarFileInfo").child("Translation");
    assert_eq!(translation.kind, 0);
    assert_eq!(translation.value_length, 4, "two words, counted as bytes");
}

#[test]
fn the_translation_agrees_with_the_table_it_names() {
    let root = parse(&version_info(&sample()));
    let translation = root.child("VarFileInfo").child("Translation");
    let language = u16::from_le_bytes([translation.value[0], translation.value[1]]);
    let code_page = u16::from_le_bytes([translation.value[2], translation.value[3]]);
    assert_eq!(language, 0x0409);
    assert_eq!(code_page, 0x04B0);
    // A reader takes these two, prints them as hex, and looks up that table.
    // Disagree and every string becomes unreachable.
    root.child("StringFileInfo")
        .child(&format!("{language:04X}{code_page:04X}"));
}

#[test]
fn the_nodes_that_only_hold_children_carry_no_value() {
    let root = parse(&version_info(&sample()));
    for key in ["StringFileInfo", "VarFileInfo"] {
        let node = root.child(key);
        assert_eq!(node.value_length, 0, "{key} should have no value");
        assert!(!node.children.is_empty(), "{key} should have children");
    }
}
