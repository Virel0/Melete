use super::*;
use crate::book_release::Wants;
use crate::books::comicinfo::ComicInfo;

fn files(paths: &[&str]) -> Vec<TorrentFile> {
    paths
        .iter()
        .map(|path| TorrentFile {
            path: (*path).to_owned(),
            size: 10,
        })
        .collect()
}

fn berserk(wants: Wants, have: &[f64], colour: Option<&str>) -> Wanted {
    Wanted {
        kind: "comic".into(),
        title: "Berserk (Colored)".into(),
        author: None,
        language: Some("en".into()),
        colour: colour.map(str::to_owned),
        wants,
        have: have.to_vec(),
        chapters: None,
        better: Default::default(),
    }
}

fn ranking() -> Vec<String> {
    vec!["CBZ".into(), "CBR".into(), "PDF".into()]
}

fn picked(volumes: &[Volume]) -> Vec<(String, String)> {
    volumes
        .iter()
        .map(|v| (v.file.path.clone(), v.name.clone()))
        .collect()
}

#[test]
fn a_pack_brings_each_wanted_volume_it_lacks_in_its_best_format() {
    let pack = files(&[
        "Berserk/Berserk v01.cbz",
        "Berserk/Berserk v02.cbr",
        "Berserk/Berserk v02.cbz",
        "Berserk/Berserk v03.pdf",
        "Berserk/Berserk v04-06.cbz",
        "Berserk/Berserk v10.5.cbz",
        "Berserk/Extras/cover.jpg",
        "Berserk/.Berserk v07.cbz",
        "Berserk/Berserk v08.epub",
    ]);
    let wanted = berserk(Wants::All, &[1.0], None);
    let all = volumes(&pack, &ranking(), &wanted, &[]).unwrap();
    assert_eq!(
        picked(&all),
        [
            ("Berserk/Berserk v02.cbz".into(), "Volume 02.cbz".into()),
            ("Berserk/Berserk v03.pdf".into(), "Volume 03.pdf".into()),
            ("Berserk/Berserk v10.5.cbz".into(), "Volume 10.5.cbz".into()),
        ],
        "volume 1 is in the library; an omnibus, a hidden copy and an EPUB aren't taken"
    );
    // Only the volumes listed.
    let listed = berserk(Wants::Listed(vec![3.0]), &[], None);
    let some = volumes(&pack, &ranking(), &listed, &[]).unwrap();
    assert_eq!(
        picked(&some),
        [("Berserk/Berserk v03.pdf".into(), "Volume 03.pdf".into())]
    );
    let none = berserk(Wants::Listed(vec![20.0]), &[], None);
    assert_eq!(
        volumes_err(&pack, &none),
        "it holds no wanted volume in a format taken (CBZ, CBR, PDF)"
    );
}

fn volumes_err(pack: &[TorrentFile], wanted: &Wanted) -> String {
    match volumes(pack, &ranking(), wanted, &[]) {
        Err(Stop::Fail(why)) => why,
        other => panic!("{other:?}"),
    }
}

#[test]
fn a_volume_is_read_from_its_name_or_from_what_the_release_said() {
    let wanted = berserk(Wants::All, &[], None);
    // The library's way of naming: the series by its folder.
    let folder = files(&["Berserk/Volume 04.cbz"]);
    assert_eq!(
        picked(&volumes(&folder, &ranking(), &wanted, &[]).unwrap()),
        [("Berserk/Volume 04.cbz".into(), "Volume 04.cbz".into())]
    );
    // A lone file whose name says no volume is the one the release's name said.
    let lone = files(&["Berserk Deluxe/berserk.cbz"]);
    assert_eq!(
        picked(&volumes(&lone, &ranking(), &wanted, &["5".into()]).unwrap()),
        [("Berserk Deluxe/berserk.cbz".into(), "Volume 05.cbz".into())]
    );
    assert!(volumes(&lone, &ranking(), &wanted, &[]).is_err());
    let odd = files(&["../Berserk v01.cbz"]);
    assert!(matches!(
        volumes(&odd, &ranking(), &wanted, &[]),
        Err(Stop::Fail(why)) if why.starts_with("Deluge lists a file with an odd path")
    ));
}

fn info(series: Option<&str>, number: Option<&str>) -> ComicInfo {
    ComicInfo {
        series: series.map(str::to_owned),
        number: number.and_then(naming::Number::parse),
        ..ComicInfo::default()
    }
}

#[test]
fn a_volume_fits_by_its_comicinfo_or_else_its_name() {
    let colour = berserk(Wants::All, &[], Some("colour"));
    let rel = "Berserk v03/Berserk v03.cbz";
    assert_eq!(
        fits::why_not(&colour, 3.0, Some(&info(Some("Berserk"), Some("3"))), rel),
        None
    );
    // A manga's number may be its chapter's: its volume counts too.
    let chapter = ComicInfo {
        volume: naming::Number::parse("3"),
        ..info(Some("Berserk"), Some("25"))
    };
    assert_eq!(fits::why_not(&colour, 3.0, Some(&chapter), rel), None);
    for (said, why) in [
        (info(Some("Vagabond"), Some("3")), "it says it's Vagabond"),
        (info(Some("Berserk"), Some("4")), "it says it's number 4"),
        (
            ComicInfo {
                black_and_white: Some(true),
                ..info(Some("Berserk"), None)
            },
            "it says it's in black and white",
        ),
        (
            ComicInfo {
                language: Some("fr".into()),
                ..info(Some("Berserk"), None)
            },
            "it says it's in another language (fr)",
        ),
    ] {
        assert_eq!(
            fits::why_not(&colour, 3.0, Some(&said), rel).as_deref(),
            Some(why)
        );
    }
    let black_and_white = berserk(Wants::All, &[], Some("black_and_white"));
    let coloured = ComicInfo {
        black_and_white: Some(false),
        ..info(Some("Berserk"), None)
    };
    assert_eq!(
        fits::why_not(&black_and_white, 3.0, Some(&coloured), rel).as_deref(),
        Some("it says it's in colour")
    );
    // Nothing inside names the series: the file's name and folder count.
    assert_eq!(fits::why_not(&colour, 3.0, None, rel), None);
    assert_eq!(
        fits::why_not(&colour, 3.0, Some(&info(None, Some("3"))), rel),
        None
    );
    assert_eq!(
        fits::why_not(&colour, 3.0, None, "Berserk/Volume 03.cbz"),
        None
    );
    assert_eq!(
        fits::why_not(&colour, 3.0, None, "Scans/Volume 03.cbz").as_deref(),
        Some("neither it nor its name says it's Berserk (Colored)")
    );
}

#[test]
fn a_chapter_is_never_taken_for_the_volume_of_its_number_or_the_one_its_in() {
    let pack = files(&[
        "Berserk/Berserk Vol.02 Ch.012.cbz",
        "Berserk/Chapter 003.cbz",
    ]);
    let wanted = berserk(Wants::All, &[], None);
    assert_eq!(
        volumes_err(&pack, &wanted),
        "it holds no wanted volume in a format taken (CBZ, CBR, PDF)"
    );
}

#[test]
fn wanted_chapters_come_home_beside_volumes_named_as_chapters() {
    let pack = files(&[
        "Berserk/Berserk v03.cbz",
        "Berserk/Berserk c020.cbz",
        "Berserk/Berserk c021.cbr",
        "Berserk/Berserk c021.cbz",
        "Berserk/Berserk c021.5.cbz",
        "Berserk/Berserk c022.cbz",
    ]);
    let wanted = Wanted {
        chapters: Some(crate::book_release::Chapters {
            from: 21.0,
            have: vec![22.0],
            ..Default::default()
        }),
        ..berserk(Wants::All, &[], None)
    };
    let all = volumes(&pack, &ranking(), &wanted, &[]).unwrap();
    assert_eq!(
        picked(&all),
        [
            ("Berserk/Berserk v03.cbz".into(), "Volume 03.cbz".into()),
            ("Berserk/Berserk c021.cbz".into(), "Chapter 021.cbz".into()),
            (
                "Berserk/Berserk c021.5.cbz".into(),
                "Chapter 021.5.cbz".into()
            ),
        ]
    );
    // One file whose own name says nothing is the chapter the release's name said.
    let one = files(&["berserk.cbz"]);
    let found = volumes(&one, &ranking(), &wanted, &["c23".to_owned()]).unwrap();
    assert_eq!(
        picked(&found),
        [("berserk.cbz".into(), "Chapter 023.cbz".into())]
    );
}

#[tokio::test]
async fn a_chapter_that_says_it_is_another_isnt_placed() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("part");
    let wanted = berserk(Wants::All, &[], None);
    let check = async |details: &str| {
        let details = format!("<ComicInfo><Series>Berserk</Series>{details}</ComicInfo>");
        crate::books::archive::testing::zip(
            &path,
            &[("ComicInfo.xml", details.as_bytes()), ("1.jpg", b"page")],
        );
        fits::misfit(&wanted, 23.0, &path, "Chapter 023.cbz", "Berserk c023.cbz").await
    };
    assert_eq!(check("<Number>23</Number><Volume>4</Volume>").await, None);
    assert_eq!(check("<Volume>4</Volume>").await, None);
    let other = check("<Number>24</Number><Volume>23</Volume>").await;
    assert_eq!(other.as_deref(), Some("it says it's number 24"));
}

#[test]
fn a_volume_here_in_black_and_white_comes_in_colour_beside_it() {
    let pack = files(&["Berserk/Berserk v01.cbz", "Berserk/Berserk v02.cbz"]);
    let wanted = Wanted {
        better: crate::book_release::Better {
            above: None,
            volumes: vec![1.0],
            language: None,
        },
        ..berserk(Wants::All, &[1.0], Some("colour"))
    };
    let taken = |coloured: bool| {
        let wanted = wanted.of_release(coloured);
        let all = volumes(&pack, &ranking(), &wanted, &[]).unwrap();
        all.into_iter().map(|v| v.name).collect::<Vec<_>>()
    };
    assert_eq!(taken(true), ["Volume 01 (Coloured).cbz", "Volume 02.cbz"]);
    assert_eq!(taken(false), ["Volume 02.cbz"]);
}
