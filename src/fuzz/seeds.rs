//! What the inputs start from: something each reader does read, from the tests' own files or
//! written here.

use std::path::Path;

/// A file of the tests' own. Read when it's needed: the image has none of them to compile in.
fn fixture(name: &str) -> Vec<u8> {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    std::fs::read(folder.join(name)).unwrap_or_else(|e| panic!("{name}: {e}"))
}

fn all(texts: &[&str]) -> Vec<Vec<u8>> {
    texts.iter().map(|t| t.as_bytes().to_vec()).collect()
}

/// What `write` puts in a file.
fn written(write: impl Fn(&Path)) -> Vec<u8> {
    let folder = tempfile::tempdir().expect("a folder");
    let path = folder.path().join("file");
    write(&path);
    std::fs::read(path).expect("it was written")
}

pub fn torrents() -> Vec<Vec<u8>> {
    let pieces = "x".repeat(20);
    vec![
        fixture("deluge/movie.torrent"),
        format!("d4:infod6:lengthi16384e4:name5:a.mkv12:piece lengthi16384e6:pieces20:{pieces}ee")
            .into(),
        format!(
            "d8:announce3:url4:infod5:filesld6:lengthi9000e4:pathl1:a5:b.mkveed4:attr1:p6:lengthi7384e4:pathl4:.pad1:0eee4:name1:n12:piece lengthi16384e6:pieces20:{pieces}7:privatei1eee"
        )
        .into(),
    ]
}

pub fn names() -> Vec<Vec<u8>> {
    let names = [
        fixture("arr_names/same.tsv"),
        fixture("arr_names/differs.tsv"),
        fixture("arr_names/music_same.tsv"),
    ];
    let names = names.map(|file| String::from_utf8(file).expect("names are text"));
    let named = names.iter().flat_map(|file| file.lines().step_by(7));
    let mut seeds: Vec<Vec<u8>> = named
        .filter(|line| !line.starts_with('#'))
        .flat_map(|line| line.split('\t').max_by_key(|field| field.len()))
        .map(|name| name.as_bytes().to_vec())
        .collect();
    seeds.extend(all(&[
        "An Author - A Series v01-05 (2019) (Digital) [EPUB]",
        "A Manga 第12巻 c001-010.5 (Colour) [Group]",
        "[Group] A Show - 01-12 (BD 1080p HEVC) [Batch][ABCD1234]",
    ]));
    seeds
}

pub fn feeds() -> Vec<Vec<u8>> {
    vec![
        fixture("prowlarr/search.xml"),
        fixture("prowlarr/caps.xml"),
        fixture("uindex/search.html"),
        fixture("uindex/search-2026-12.html"),
        br#"[{"id":"1","name":"A Film","info_hash":"0123456789ABCDEF0123456789ABCDEF01234567","leechers":"1","seeders":"2","size":"3","added":"1700000000","category":"207"}]"#.to_vec(),
    ]
}

pub fn subtitles() -> Vec<Vec<u8>> {
    // As many lines as a script needs to be taken for an episode's, one of them placed.
    let lines: String = (10..50)
        .map(|n| format!("Dialogue: 0,0:01:{n}.00,0:01:{n}.90,Default,,0,0,0,,Line {n}, there\n"))
        .collect();
    let script = format!(
        r"[Script Info]
PlayResX: 1920
[V4+ Styles]
Format: Name, Fontname
Style: Default,Arial
[Fonts]
fontname: a.ttf
abc
[Events]
Format: Layer, Start, End, Style, Name, MarginL, MarginR, MarginV, Effect, Text
{lines}Comment: 0,0:00:05.00,0:00:06.00,Default,,0,0,0,,no
Dialogue: 0,0:02:00.00,0:02:04.00,Default,,0,0,0,,{{\pos(1,2)\fad(9,9)}}A sign
"
    );
    vec![
        script.into(),
        b"1\r\n00:00:01,000 --> 00:00:04,000\r\nHello <i>there</i>.\r\n\r\n".to_vec(),
        // Shift JIS, and UTF-16 with its mark.
        b"1\n00:00:01,000 --> 00:00:02,000\n\x82\xb1\x82\xf1\x82\xc9\n".to_vec(),
        b"\xff\xfe1\0\n\0a\0".to_vec(),
    ]
}

pub fn lyrics() -> Vec<Vec<u8>> {
    all(&[
        "[ti:A Song]\n[offset:+500]\n[00:12.00]One\n[00:15.30][01:02.5]Two\n[02:00]\n",
        "<00:01.00>word <00:02.00>by word\nOne\nTwo\n",
    ])
}

pub fn archives() -> Vec<Vec<u8>> {
    use crate::books::archive::testing::zip;
    vec![
        written(|at| {
            zip(
                at,
                &[
                    ("a/1.jpg", b"one"),
                    ("a/2.jpg", b"two"),
                    ("ComicInfo.xml", b"<ComicInfo/>"),
                ],
            )
        }),
        written(|at| {
            zip(
                at,
                &[
                    ("../a", b"out"),
                    ("/etc/b", b"out"),
                    ("c/", b""),
                    ("d", &[0; 5000]),
                ],
            )
        }),
    ]
}

pub fn books() -> Vec<Vec<u8>> {
    let words = r##"<dc:title id="t">A Book</dc:title><dc:creator opf:role="aut">An Author</dc:creator><dc:language>en</dc:language><dc:identifier id="id">urn:isbn:9780000000002</dc:identifier><meta refines="#t" property="title-type">main</meta><meta name="calibre:series" content="A Series"/><meta name="calibre:series_index" content="2.5"/>"##;
    vec![written(|at| {
        crate::books::epub::testing::epub(at, words, &[])
    })]
}

pub fn book_texts() -> Vec<Vec<u8>> {
    all(&[
        r#"<?xml version="1.0"?><ComicInfo><Title>One</Title><Series>A Series</Series><Number>1.5</Number><Year>2020</Year><AgeRating>Teen</AgeRating><Manga>YesAndRightToLeft</Manga></ComicInfo>"#,
        r#"<container><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
        "../images/cover%20art.png#part",
        "%2e%2e/%2e%2e/a",
    ])
}

pub fn nfos() -> Vec<Vec<u8>> {
    vec![
        br#"<movie><title>A Film</title><year>2001</year><uniqueid type="tmdb" default="true">123</uniqueid><uniqueid type="imdb">tt0000001</uniqueid></movie>"#.to_vec(),
        fixture("fuzz/links.nfo"),
    ]
}

pub fn playlists() -> Vec<Vec<u8>> {
    all(&[
        "Track Name,Artist Name(s),Album Name,Duration (ms),ISRC\n\"A \"\"Song\"\"\",An Artist,An Album,215000,USABC0000001\n",
        "An Artist - A Song\nAnother - Two (Live) 3:45\n",
    ])
}

pub fn proxy_headers() -> Vec<Vec<u8>> {
    let mut seeds = all(&[
        "PROXY TCP4 203.0.113.9 192.0.2.1 51234 443\r\n",
        "PROXY TCP6 2001:db8::1 2001:db8::2 51234 443\r\n",
        "PROXY UNKNOWN\r\n",
    ]);
    seeds.push(
        [
            &[0x21, 0x11, 0, 12][..],
            &[203, 0, 113, 9, 192, 0, 2, 1, 1, 2, 3, 4],
        ]
        .concat(),
    );
    seeds.push([&[0x21, 0x21, 0, 36][..], &[0x20; 36]].concat());
    seeds
}
