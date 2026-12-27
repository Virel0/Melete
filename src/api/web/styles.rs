pub(super) const STYLES: &str = include_str!("../../web/app.css");
/// The styles that follow app.css, in the order the page links them: later rules win, so the
/// order matters.
pub(super) const MORE_STYLES: [(&str, &str); 11] = [
    ("library.css", include_str!("../../web/library.css")),
    ("tools.css", include_str!("../../web/tools.css")),
    ("shell.css", include_str!("../../web/shell.css")),
    ("player.css", include_str!("../../web/player.css")),
    ("manage.css", include_str!("../../web/manage.css")),
    ("listen.css", include_str!("../../web/listen.css")),
    ("watch.css", include_str!("../../web/watch.css")),
    ("title.css", include_str!("../../web/title.css")),
    ("books.css", include_str!("../../web/books.css")),
    ("stats.css", include_str!("../../web/stats.css")),
    ("replay.css", include_str!("../../web/replay.css")),
];
