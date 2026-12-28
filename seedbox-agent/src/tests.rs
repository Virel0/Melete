use super::*;
use std::fs;

fn request(root: &str, file: &str) -> Vec<u8> {
    let mut input = HELLO.to_vec();
    for name in [root, file] {
        input.extend((name.len() as u16).to_be_bytes());
        input.extend(name.as_bytes());
    }
    input.extend(10u64.to_be_bytes());
    input
}

#[test]
fn only_matching_pieces_from_the_approved_tree() {
    let path = fs::canonicalize(std::env::temp_dir())
        .unwrap()
        .join(format!("msba-{}", std::process::id()));
    fs::create_dir(&path).unwrap();
    let root = path.to_str().unwrap();
    let pin = marker(root);
    let media = path.join("movie");
    let data = b"0123456789";
    fs::write(&media, data).unwrap();
    let mut input = request(root, "movie");
    assert!(select(&mut input.as_slice(), "wrong").is_err());
    for hash in [[0; 20], Sha1::digest(b"456").into(), [0; 20]] {
        input.extend(4u64.to_be_bytes());
        input.extend(3u32.to_be_bytes());
        input.extend(hash);
    }
    let mut out = Vec::new();
    serve(input.as_slice(), &mut out, &pin, || {}).unwrap();
    assert_eq!(out, b"MSBA\x03\0\0\0\0\0\0\0\x03456\0\0\0\0");
    assert!(serve(&input[..input.len() - 1], Vec::new(), &pin, || {}).is_err());
    fs::write(&media, &data[..6]).unwrap();
    out.clear();
    serve(input.as_slice(), &mut out, &pin, || {}).unwrap();
    assert_eq!(&out[5..], &[0; 12]);
    input.extend(u64::MAX.to_be_bytes());
    input.extend([0xff; 24]);
    assert!(serve(&input[..], Vec::new(), &pin, || {}).is_err());
    std::os::unix::fs::symlink(&path, path.join("dir")).unwrap();
    std::os::unix::fs::symlink(&media, path.join("link")).unwrap();
    for bad in [
        "",
        "../movie",
        "./movie",
        "dir/movie",
        "/movie",
        "link",
        "movie/",
        "movie\n",
    ] {
        assert!(select(&mut request(root, bad).as_slice(), &pin).is_err());
    }
    fs::hard_link(&media, path.join("alias")).unwrap();
    assert!(select(&mut request(root, "movie").as_slice(), &pin).is_err());
    fs::remove_dir_all(path).unwrap();
}
