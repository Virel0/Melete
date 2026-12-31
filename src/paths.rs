//! Paths that others name (an archive, a torrent, the database, Deluge), kept inside the folder
//! they belong in. By itself, so that `proofs/` can compile it too: [`plain`] and [`climbs`]
//! are proved there, and written byte by byte so that they can be.

use std::path::{Component, Path, PathBuf};

/// Whether `path` is nothing but plain names one below another: relative, and no part of it
/// empty, "." or "..". Put after a folder, it's always inside that folder.
pub fn plain(path: &str) -> bool {
    parts(path, |part| part != Odd::No)
}

/// Whether a part of `path` is "..", which could lead out of the folder it's put after.
pub fn climbs(path: &str) -> bool {
    !parts(path, |part| part == Odd::Up)
}

/// What a part of a path is, when it isn't a name.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Odd {
    No,
    Empty,
    Here,
    Up,
}

/// Whether `refused` takes none of the parts between the slashes of `path`.
fn parts(path: &str, refused: impl Fn(Odd) -> bool) -> bool {
    let mut part = Odd::Empty;
    for byte in path.bytes() {
        part = match (byte, part) {
            (b'/', odd) if refused(odd) => return false,
            (b'/', _) => Odd::Empty,
            (b'.', Odd::Empty) => Odd::Here,
            (b'.', Odd::Here) => Odd::Up,
            _ => Odd::No,
        };
    }
    !refused(part)
}

/// `name` as a path inside the archive, or None when it would leave it or isn't a file: no
/// absolute paths, no `..`, no backslashes or NULs, no folders.
pub fn safe_name(name: &str) -> Option<String> {
    if name.starts_with('/') || name.ends_with('/') || name.contains(['\\', '\0']) || climbs(name) {
        return None;
    }
    let names: Vec<&str> = name
        .split('/')
        .filter(|part| !matches!(*part, "" | "."))
        .collect();
    Some(names.join("/")).filter(|name| plain(name))
}

/// A path inside a library, as stored: relative, with no way out of it.
pub fn inside(root: &Path, rel_path: &str) -> Option<PathBuf> {
    let rel = Path::new(rel_path);
    let named = rel.components().all(|c| matches!(c, Component::Normal(_)));
    (named && !rel_path.is_empty() && !climbs(rel_path)).then(|| root.join(rel))
}

/// `path`, which is `from` or inside it, as it is with `from`'s content seen at `to`; None when
/// it's outside `from` or could lead out of it.
pub fn moved(path: &str, from: &str, to: &str) -> Option<String> {
    let rest = path.trim_end_matches('/').strip_prefix(from)?;
    if !(rest.is_empty() || rest.starts_with('/')) || climbs(rest) {
        return None;
    }
    Some(match to {
        "/" if rest.is_empty() => "/".to_owned(),
        "/" => rest.to_owned(),
        _ => format!("{to}{rest}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Every text of up to seven of the characters that matter, against the rules as they're
    /// written with the standard library.
    #[test]
    fn the_rules_agree_with_the_standard_librarys_way_of_taking_paths_apart() {
        let mut texts = vec![String::new()];
        let mut from = 0;
        for _ in 0..7 {
            let until = texts.len();
            for at in from..until {
                for c in ["/", ".", "a", "é"] {
                    texts.push(format!("{}{c}", texts[at]));
                }
            }
            from = until;
        }
        for text in &texts {
            let odd = |p: &str| matches!(p, "" | "." | "..");
            assert_eq!(plain(text), !text.split('/').any(odd), "{text:?}");
            assert_eq!(climbs(text), text.split('/').any(|p| p == ".."), "{text:?}");
            // What's let through stays below the folder it's put after.
            let below = |path: &Path| {
                path.starts_with("/m")
                    && !path.components().any(|c| matches!(c, Component::ParentDir))
            };
            if let Some(path) = inside(Path::new("/m"), text) {
                assert!(below(&path), "{text:?}");
            }
            if let Some(name) = safe_name(text) {
                assert!(plain(&name), "{text:?}");
            }
            for given in [format!("/d{text}"), text.clone()] {
                if let Some(path) = moved(&given, "/d", "/m") {
                    assert!(below(Path::new(&path)), "{given:?}");
                }
            }
        }
    }

    #[test]
    fn a_folder_seen_elsewhere_keeps_its_place() {
        let at = |path, to| moved(path, "/done", to);
        assert_eq!(at("/done/a/b/", "/files").as_deref(), Some("/files/a/b"));
        assert_eq!(at("/done", "/files").as_deref(), Some("/files"));
        assert_eq!(at("/done/a", "/").as_deref(), Some("/a"));
        assert_eq!(at("/done", "/").as_deref(), Some("/"));
        for outside in ["/done2/a", "/other", "done/a", "/done/../a", "/done/a/.."] {
            assert_eq!(at(outside, "/files"), None, "{outside}");
        }
    }
}
