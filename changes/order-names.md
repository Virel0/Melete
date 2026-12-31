### Added

- A series that follows one of TMDB's orders by story arcs shows the arcs by name ("Harbour")
  instead of "Season 1", and an absolute order shows as one list, "All episodes", in the web pages
  and as `season_names` and `name` in the API.
- A season that comes out after its series was added is listed by itself, and looked for when the
  season before it is. Until now it had to be switched on by hand. A series wanted only for single
  seasons people asked for lists the new one without looking for it.

### Changed

- When several of TMDB's orders fit a series' files equally well, Melete follows the one files are
  usually named by: TheTVDB's, then the seasons as they aired, then streaming and disc orders. It
  used to follow none. With two just as usual, it still leaves the choice to an admin.
- The list of orders on a series' Manage page puts the likeliest first and says what each one is.

### Fixed

- After switching to an order with fewer seasons, the old order's seasons no longer stay on the
  series' page as "not monitored".
