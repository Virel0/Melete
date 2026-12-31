//! `docs/OUTSIDE-ADDRESSES.md` names every outside address the code knows: an address in the
//! hand-written Rust under `src/` that isn't in its table fails here, and so does one in the
//! table the code no longer has. What it can't see: an address put together from pieces, or one
//! an admin enters or a service answers with.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

/// Hosts in the code that nothing is ever asked of: names of formats, and examples shown beside
/// a setting.
const NOT_CONTACTED: &[&str] = &[
    // XML namespaces and JSON-LD vocabularies, which are written as addresses.
    "a9.com",
    "ns.adobe.com",
    "opds-spec.org",
    "purl.org",
    "readium.org",
    "schema.org",
    "vaemendis.net",
    "www.idpf.org",
    "www.w3.org",
    // Suggested as a webhook's address.
    "ntfy.sh",
    // Trackers put in the magnet links made for The Pirate Bay's results: Deluge, on the download
    // server, asks them; Melete doesn't.
    "exodus.desync.com",
    "open.stealth.si",
    "tracker.openbittorrent.com",
    "tracker.opentrackr.org",
    "tracker.torrent.eu.org",
    // In the stand-in MusicBrainz the tests ask.
    "www.radiohead.com",
    // Links MusicBrainz gives, recognised by their host.
    "youtube.com",
    "music.youtube.com",
];

/// The ends of names that make a word on its own an address rather than, say, a file's name.
const ENDINGS: &[&str] = &["ai", "com", "io", "net", "org", "si"];

fn rust_files(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap();
        // The firewall's own list holds every address, asked for or not: `src/firewall/tests.rs`
        // holds it to the table.
        if path.ends_with("src/firewall/known.rs") {
            continue;
        }
        // Tests talk to made-up hosts, and to servers of their own.
        if name.starts_with("tests") || name.ends_with("_tests.rs") || name.starts_with("testing") {
            continue;
        }
        if path.is_dir() {
            rust_files(&path, out);
        } else if name.ends_with(".rs") {
            out.push(path);
        }
    }
}

/// `text` without its test module and its comments.
fn code(text: &str) -> String {
    let lines: Vec<&str> = text.lines().collect();
    let end = lines
        .windows(2)
        .position(|w| w[0] == "#[cfg(test)]" && w[1].contains("mod ") && w[1].ends_with('{'))
        .unwrap_or(lines.len());
    lines[..end]
        .iter()
        .filter(|l| !l.trim_start().starts_with("//"))
        .fold(String::new(), |all, l| all + l + "\n")
}

/// `text` as a host's name, `*.` standing for what's filled in or matched by its end; None when
/// it isn't one with a dot in it.
fn host(text: &str) -> Option<String> {
    let end = text.find(['/', ':', '?', '#']).unwrap_or(text.len());
    let text = &text[..end];
    let text = match text.strip_prefix('.') {
        Some(rest) => format!("*.{rest}"),
        None if text.starts_with('{') => format!("*{}", text.split_once('}')?.1),
        None => text.to_owned(),
    };
    let labels: Vec<&str> = text
        .strip_prefix("*.")
        .unwrap_or(&text)
        .split('.')
        .collect();
    let plain = |l: &&str| {
        !l.is_empty()
            && l.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    };
    let last = labels.last()?;
    (labels.len() > 1 && labels.iter().all(plain) && !last.bytes().all(|b| b.is_ascii_digit()))
        .then_some(text)
}

/// The hosts in the string literals of `code`: after a `://`, or a literal that's a host alone.
fn hosts(code: &str) -> BTreeSet<String> {
    let mut found = BTreeSet::new();
    for literal in code.split('"') {
        let mut rest = literal;
        while let Some(at) = rest.find("://") {
            rest = &rest[at + 3..];
            let end = rest
                .find(|c: char| c.is_whitespace() || matches!(c, '\\' | '<' | ')' | ',' | '\''))
                .unwrap_or(rest.len());
            found.extend(host(&rest[..end]));
        }
        if let Some(alone) = host(literal)
            && ENDINGS.iter().any(|e| alone.ends_with(&format!(".{e}")))
        {
            found.insert(alone);
        }
    }
    found.retain(|h| !h.contains("example") && !NOT_CONTACTED.contains(&h.as_str()));
    found
}

/// The addresses in the first column of the table in `page`.
fn listed(page: &str) -> BTreeSet<String> {
    page.lines()
        .filter_map(|l| l.strip_prefix("| `"))
        .filter_map(|l| l.split(" | ").next())
        .flat_map(|first| first.split('`').step_by(2).map(str::to_owned))
        .collect()
}

#[test]
fn every_outside_address_in_the_code_is_in_the_table() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let page = std::fs::read_to_string(root.join("docs/OUTSIDE-ADDRESSES.md")).unwrap();
    let listed = listed(&page);
    let mut files = Vec::new();
    rust_files(&root.join("src"), &mut files);
    let mut known = BTreeSet::new();
    let mut missing = Vec::new();
    for file in files {
        for host in hosts(&code(&std::fs::read_to_string(&file).unwrap())) {
            if !listed.contains(&host) {
                missing.push(format!(
                    "{}: {host}",
                    file.strip_prefix(root).unwrap().display()
                ));
            }
            known.insert(host);
        }
    }
    assert!(
        missing.is_empty(),
        "not in docs/OUTSIDE-ADDRESSES.md; add what turns each on, and what it's sent to the \
         README's Privacy section:\n{}",
        missing.join("\n")
    );
    let gone: Vec<&String> = listed.difference(&known).collect();
    assert!(
        gone.is_empty(),
        "in the table but not in the code: {gone:?}"
    );
}

#[test]
fn addresses_are_found_as_the_code_writes_them() {
    let code = code(
        r#"
        // "https://comment.org"
        const BASE: &str = "https://api.service.org/v1";
        let a = format!("https://{word}.check.service.net/");
        let ok = host.ends_with(".service.com") || host == "service.com";
        const SERVERS: [&str; 1] = ["ns1.service.io:53"];
        let not = ("video.mkv", "192.168.1.10", "http://127.0.0.1:1", "v1.2", "http://slskd:5030");
#[cfg(test)]
mod tests {
        const T: &str = "https://test.org";
"#,
    );
    let found: Vec<String> = hosts(&code).into_iter().collect();
    assert_eq!(
        found,
        [
            "*.check.service.net",
            "*.service.com",
            "api.service.org",
            "ns1.service.io",
            "service.com"
        ]
    );
}
