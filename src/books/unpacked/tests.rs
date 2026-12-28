use super::testing::{rar4, rar5, seven_zip};
use super::*;

const FILES: [(&str, &[u8]); 4] = [
    ("Ch 1/01.jpg", b"the first page"),
    ("Ch 1/02 日本.jpg", b"the second"),
    ("../escape.jpg", b"out of here"),
    ("ComicInfo.xml", b"<ComicInfo/>"),
];

fn names(archive: &Archive) -> Vec<String> {
    let mut names: Vec<String> = archive.names().map(str::to_owned).collect();
    names.sort();
    names
}

#[test]
fn rars_and_7_zips_are_read_as_zips_whatever_their_names_say() {
    let dir = tempfile::tempdir().unwrap();
    for (name, bytes) in [("new.cbr", rar5(&FILES)), ("old.cbz", rar4(&FILES))] {
        let path = dir.path().join(name);
        std::fs::write(&path, bytes).unwrap();
        let mut archive = open(&path).unwrap();
        let safe = ["Ch 1/01.jpg", "Ch 1/02 日本.jpg", "ComicInfo.xml"];
        assert_eq!(names(&archive), safe, "{name}");
        assert_eq!(
            archive.read("Ch 1/02 日本.jpg", 100).unwrap(),
            b"the second"
        );
    }
    let folder = dir.path().join("folder");
    std::fs::create_dir(&folder).unwrap();
    std::fs::write(folder.join("1.jpg"), b"one").unwrap();
    let path = dir.path().join("a.cb7");
    seven_zip(&folder, &path);
    assert_eq!(open(&path).unwrap().read("1.jpg", 9).unwrap(), b"one");
    // A ZIP that's called a CBR is read as it is.
    let path = dir.path().join("zip.cbr");
    crate::books::archive::testing::zip(&path, &[("1.jpg", b"one")]);
    assert_eq!(open(&path).unwrap().read("1.jpg", 9).unwrap(), b"one");
}

#[test]
fn one_thats_damaged_or_something_else_says_so() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.cbr");
    let whole = rar5(&FILES);
    let at = |what: &[u8]| whole.windows(what.len()).position(|w| w == what).unwrap();
    // Cut inside a page, and a file's header spoilt.
    let cut = &whole[..at(b"the first") + 5];
    let mut spoilt = whole.clone();
    spoilt[at(b"ComicInfo")] ^= 1;
    for bytes in [cut, &spoilt] {
        std::fs::write(&path, bytes).unwrap();
        let err = open(&path).err().unwrap();
        assert!(!not_now(&err));
        assert!(err.to_string().starts_with("it's damaged"), "{err:#}");
    }
    std::fs::write(&path, b"something else").unwrap();
    assert_eq!(open(&path).err().unwrap().to_string(), "not a ZIP archive");
}

#[test]
fn whats_unpacked_is_kept_for_the_next_page_until_the_comic_changes() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("a.cbr");
    let kept = || {
        let all = KEPT.lock().unwrap();
        let mut one = all.iter().filter(|k| k.stamp.0 == path);
        let file = one.next().unwrap().file.lock().unwrap().clone().unwrap();
        assert!(one.next().is_none());
        file
    };
    std::fs::write(&path, rar5(&FILES)).unwrap();
    let page = |name: &str| open_to_read(&path).unwrap().read(name, 100).unwrap();
    assert_eq!(page("Ch 1/01.jpg"), b"the first page");
    let first = kept();
    assert_eq!(page("ComicInfo.xml"), b"<ComicInfo/>");
    assert!(Arc::ptr_eq(&first, &kept()));
    // Two at once read the one copy without getting in each other's way.
    std::thread::scope(|scope| {
        for _ in 0..4 {
            scope.spawn(|| {
                for _ in 0..20 {
                    assert_eq!(page("Ch 1/01.jpg"), b"the first page");
                }
            });
        }
    });
    std::fs::write(&path, rar5(&[("Ch 1/01.jpg", b"another first page")])).unwrap();
    assert_eq!(page("Ch 1/01.jpg"), b"another first page");
    assert!(!Arc::ptr_eq(&first, &kept()));
}
