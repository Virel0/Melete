use super::*;
use crate::books::archive::testing::zip;

const CONTAINER: &[u8] = br#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#;

/// A package listing `items` (id, href, media type, properties) with `spine` (idrefs).
fn opf(items: &[(&str, &str, &str, &str)], spine: &[&str], toc: Option<&str>) -> String {
    let items: String = items
        .iter()
        .map(|(id, href, kind, properties)| {
            format!(
                r#"<item id="{id}" href="{href}" media-type="{kind}" properties="{properties}"/>"#
            )
        })
        .collect();
    let spine: String = spine
        .iter()
        .map(|id| format!(r#"<itemref idref="{id}"/>"#))
        .collect();
    let toc = toc.map(|t| format!(r#" toc="{t}""#)).unwrap_or_default();
    format!(
        r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf" version="3.0"><metadata/><manifest>{items}</manifest><spine{toc}>{spine}</spine></package>"#
    )
}

fn doc(body: &str) -> Vec<u8> {
    format!(r#"<html xmlns="http://www.w3.org/1999/xhtml"><head><title>t</title></head><body>{body}</body></html>"#)
        .into_bytes()
}

const XHTML: &str = "application/xhtml+xml";

#[test]
fn chapters_follow_the_table_of_contents() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("b.epub");
    let package = opf(
        &[
            ("cover", "text/cover.xhtml", XHTML, ""),
            ("c1", "text/c1.xhtml", XHTML, ""),
            ("c1b", "text/c1b.xhtml", XHTML, ""),
            ("c2", "text/c2.xhtml", XHTML, ""),
            ("nav", "nav.xhtml", XHTML, "nav"),
            ("css", "style.css", "text/css", ""),
            ("art", "images/art.png", "image/png", ""),
            ("vector", "images/v.svg", "image/svg+xml", ""),
            ("front", "images/front.jpg", "image/jpeg", "cover-image"),
        ],
        &["cover", "c1", "c1b", "missing", "c2", "css"],
        None,
    );
    let nav = r##"<html xmlns="http://www.w3.org/1999/xhtml" xmlns:epub="http://www.idpf.org/2007/ops"><body>
        <nav epub:type="landmarks"><a href="text/c2.xhtml">Not the contents</a></nav>
        <nav epub:type="toc"><ol><li><a href="text/c1.xhtml#start">The <i>First</i>
          Chapter</a></li><li><a href="text/c2.xhtml">Second</a></li>
          <li><a href="https://example.com/">Away</a></li></ol></nav></body></html>"##;
    zip(
        &path,
        &[
            ("META-INF/container.xml", CONTAINER),
            ("OEBPS/content.opf", package.as_bytes()),
            ("OEBPS/nav.xhtml", nav.as_bytes()),
            (
                "OEBPS/text/cover.xhtml",
                &doc(r#"<img src="../images/front.jpg"/>"#),
            ),
            (
                "OEBPS/text/c1.xhtml",
                &doc("<h1>I</h1><p>One two three.</p>"),
            ),
            (
                "OEBPS/text/c1b.xhtml",
                &doc(r#"<h2>Part two</h2><p>Four five.</p><img src="../images/art.png"/>"#),
            ),
            ("OEBPS/text/c2.xhtml", &doc("<p>Six.</p>")),
        ],
    );
    let (mut archive, layout) = open(&path).unwrap();
    assert_eq!(
        layout.spine,
        [
            "OEBPS/text/cover.xhtml",
            "OEBPS/text/c1.xhtml",
            "OEBPS/text/c1b.xhtml",
            "OEBPS/text/c2.xhtml"
        ]
    );
    // Only images that can be drawn, in the package's order.
    assert_eq!(
        layout.images,
        ["OEBPS/images/art.png", "OEBPS/images/front.jpg"]
    );
    let chapters = chapters(&mut archive, &layout).unwrap();
    let chapter = |title: Option<&str>, parts: &[&str], words, images| Chapter {
        title: title.map(str::to_owned),
        parts: parts.iter().map(|p| format!("OEBPS/text/{p}")).collect(),
        words,
        images,
    };
    assert_eq!(
        chapters,
        [
            chapter(None, &["cover.xhtml"], 0, 1),
            chapter(Some("The First Chapter"), &["c1.xhtml", "c1b.xhtml"], 8, 1),
            chapter(Some("Second"), &["c2.xhtml"], 1, 0),
        ]
    );
}

#[test]
fn an_ncx_names_chapters_when_there_is_no_nav() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("b.epub");
    let package = opf(
        &[
            ("c1", "c1.xhtml", XHTML, ""),
            ("c2", "c2.xhtml", XHTML, ""),
            ("toc", "toc.ncx", "application/x-dtbncx+xml", ""),
        ],
        &["c1", "c2"],
        Some("toc"),
    );
    let ncx = r#"<ncx xmlns="http://www.daisy.org/z3986/2005/ncx/"><navMap>
        <navPoint id="a"><navLabel><text>Opening</text></navLabel><content src="c1.xhtml"/>
          <navPoint id="b"><navLabel><text>Inner</text></navLabel><content src="c2.xhtml#x"/></navPoint>
        </navPoint></navMap></ncx>"#;
    zip(
        &path,
        &[
            ("META-INF/container.xml", CONTAINER),
            ("OEBPS/content.opf", package.as_bytes()),
            ("OEBPS/toc.ncx", ncx.as_bytes()),
            ("OEBPS/c1.xhtml", &doc("<p>a</p>")),
            ("OEBPS/c2.xhtml", &doc("<p>b</p>")),
        ],
    );
    let (mut archive, layout) = open(&path).unwrap();
    let titles: Vec<_> = chapters(&mut archive, &layout)
        .unwrap()
        .into_iter()
        .map(|c| c.title.unwrap())
        .collect();
    assert_eq!(titles, ["Opening", "Inner"]);
}

#[test]
fn without_contents_each_heading_starts_a_chapter() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("b.epub");
    let package = opf(
        &[
            ("a", "a.xhtml", XHTML, ""),
            ("b", "b.xhtml", XHTML, ""),
            ("c", "c.xhtml", XHTML, ""),
            ("bad", "bad.xhtml", XHTML, ""),
        ],
        &["a", "b", "bad", "c"],
        None,
    );
    zip(
        &path,
        &[
            ("META-INF/container.xml", CONTAINER),
            ("OEBPS/content.opf", package.as_bytes()),
            ("OEBPS/a.xhtml", &doc("<h1>One</h1><p>a</p>")),
            ("OEBPS/b.xhtml", &doc("<p>more of one</p>")),
            (
                "OEBPS/bad.xhtml",
                b"<html><body><p>not closed</body></html>",
            ),
            ("OEBPS/c.xhtml", &doc("<h2>Two</h2>")),
        ],
    );
    let (mut archive, layout) = open(&path).unwrap();
    let chapters = chapters(&mut archive, &layout).unwrap();
    let summary: Vec<_> = chapters
        .iter()
        .map(|c| (c.title.as_deref().unwrap(), c.parts.len(), c.words))
        .collect();
    assert_eq!(summary, [("One", 2, 5), ("Two", 1, 1)]);
}

#[test]
fn a_copy_protected_book_is_never_opened() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("b.epub");
    let package = opf(&[("a", "a.xhtml", XHTML, "")], &["a"], None);
    zip(
        &path,
        &[
            ("META-INF/container.xml", CONTAINER),
            ("META-INF/rights.xml", b"<rights/>"),
            ("OEBPS/content.opf", package.as_bytes()),
            ("OEBPS/a.xhtml", &doc("<p>a</p>")),
        ],
    );
    let err = open(&path).err().unwrap();
    assert!(format!("{err:#}").contains("copy protected"), "{err:#}");
}

#[test]
fn a_huge_manifest_is_read_only_up_to_its_cap_and_images_are_found_by_path() {
    // Each image listed twice, and more items than are read: reading stops at the cap, and an
    // image's place is found by its path.
    let items: Vec<(String, String)> = (0..MOST_ITEMS + 500)
        .map(|n| (format!("i{n}"), format!("images/{}.jpg", n / 2)))
        .collect();
    let items: Vec<(&str, &str, &str, &str)> = items
        .iter()
        .map(|(id, href)| (id.as_str(), href.as_str(), "image/jpeg", ""))
        .collect();
    let package = opf(&items, &[], None);
    let layout = layout(&package, "OEBPS/content.opf").unwrap();
    assert_eq!(layout.images.len(), MOST_ITEMS / 2);
    assert_eq!(layout.image("OEBPS/images/7.jpg"), Some(7));
    assert_eq!(layout.image("OEBPS/images/4000.jpg"), Some(4_000));
    assert_eq!(layout.image("OEBPS/images/missing.jpg"), None);
}
