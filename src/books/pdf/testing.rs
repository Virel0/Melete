//! PDFs made for tests, and the built program that draws them.

use std::path::PathBuf;

/// A PDF of one page of 600 by 800 points, encrypted (AES-256) with an empty user password, so
/// any reader opens it without asking for one.
pub(crate) const ENCRYPTED: &[u8] = include_bytes!("../../../tests/fixtures/pdf/encrypted.pdf");

/// A PDF with one page per `(width, height)` in points, each a black square in its corner.
pub(crate) fn pdf(pages: &[(u32, u32)]) -> Vec<u8> {
    pdf_of(pages, "0 0 0 rg 0 0 10 10 re f")
}

/// A PDF with one page per `(width, height)` in points, each drawn by `content`.
pub(crate) fn pdf_of(pages: &[(u32, u32)], content: &str) -> Vec<u8> {
    pdf_with(pages, content, None)
}

/// A one-page PDF whose document information dictionary is `info`, such as
/// `/Title (Dune) /Author (Frank Herbert)`.
pub(crate) fn pdf_with_info(info: &str) -> Vec<u8> {
    pdf_with(&[(600, 800)], "0 0 0 rg 0 0 10 10 re f", Some(info))
}

fn pdf_with(pages: &[(u32, u32)], content: &str, info: Option<&str>) -> Vec<u8> {
    let mut objects: Vec<String> = vec!["<< /Type /Catalog /Pages 2 0 R >>".into(), String::new()];
    let mut kids = Vec::new();
    for (width, height) in pages {
        let page = objects.len() + 1;
        kids.push(format!("{page} 0 R"));
        objects.push(format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {width} {height}] /Contents {} 0 R >>",
            page + 1
        ));
        objects.push(format!(
            "<< /Length {} >>\nstream\n{content}\nendstream",
            content.len()
        ));
    }
    objects[1] = format!(
        "<< /Type /Pages /Kids [{}] /Count {} >>",
        kids.join(" "),
        pages.len()
    );
    let info = info.map(|info| {
        objects.push(format!("<< {info} >>"));
        format!(" /Info {} 0 R", objects.len())
    });
    let mut out = b"%PDF-1.7\n".to_vec();
    let mut offsets = Vec::new();
    for (i, object) in objects.iter().enumerate() {
        offsets.push(out.len());
        out.extend_from_slice(format!("{} 0 obj\n{object}\nendobj\n", i + 1).as_bytes());
    }
    let xref = out.len();
    out.extend_from_slice(
        format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).as_bytes(),
    );
    for offset in offsets {
        out.extend_from_slice(format!("{offset:010} 00000 n \n").as_bytes());
    }
    out.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R{} >>\nstartxref\n{xref}\n%%EOF\n",
            objects.len() + 1,
            info.unwrap_or_default()
        )
        .as_bytes(),
    );
    out
}

/// The `melete` program cargo built beside these tests, which draws PDFs as `pdf-page`.
pub(crate) fn renderer() -> PathBuf {
    let deps = std::env::current_exe().unwrap();
    let path = deps.parent().unwrap().parent().unwrap().join("melete");
    assert!(
        path.is_file(),
        "{} isn't built; `cargo test` builds it with the tests",
        path.display()
    );
    path
}
