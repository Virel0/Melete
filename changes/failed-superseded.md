### Fixed

- A failed download no longer stays a failure once another download brings in what it was
  for: the same wanted movie, album or song, or every episode of the season it was for,
  finished after the failed one was grabbed, whichever was grabbed first. Downloads marks it
  "Another try got it" with no Search again or Try again, a title's page and the progress list
  leave it out, and admin health doesn't count it. Downloads give the id of the one that
  brought it in (`superseded_by`). A failed upgrade of something already in the library is
  still a failure.
