//! What the import found and would write, as it prints it.

use super::*;

/// The report: for each person, what was found, what would be written, and what wasn't
/// found here.
pub fn report(plan: &Plan) -> String {
    use std::fmt::Write as _;
    let mut out = String::new();
    if plan.people.is_empty() {
        out.push_str("No Jellyfin user is mapped to a Melete user.\n");
    }
    for p in &plan.people {
        let count = |f: fn(&Write) -> bool| p.writes.iter().filter(|w| f(w)).count();
        let marks = count(|w| matches!(w, Write::Watched { .. }));
        let positions = count(|w| matches!(w, Write::Position { .. }));
        let favourites =
            count(|w| matches!(w, Write::FavouriteMovie(_) | Write::FavouriteSeries(_)));
        let _ = writeln!(out, "{} → {}", p.jellyfin_name, p.melete_name);
        let _ = writeln!(
            out,
            "  found here: {} watched, {} started, {} favourites",
            p.watched, p.started, p.favourites
        );
        let _ = writeln!(
            out,
            "  to write: {marks} files watched, {positions} positions, {favourites} favourites (the rest Melete has already)"
        );
        if p.favourite_episodes > 0 {
            let _ = writeln!(
                out,
                "  left: {} favourite episodes (Melete keeps favourite movies and series only)",
                p.favourite_episodes
            );
        }
        if !p.not_found.is_empty() {
            let _ = writeln!(out, "  not found here ({}):", p.not_found.len());
            for line in &p.not_found {
                let _ = writeln!(out, "    {line}");
            }
        }
    }
    out
}
