### Added

- Machine-made subtitles, made from speech or translated, can now be shown styled: players
  that draw ASS, the web player among them, get them as ASS made from their lines on request
  (`GET /api/v1/stream/{token}/subtitles/{track}.ass`). White letters in Source Sans 3
  Semibold with a dark outline and a soft shadow, sized to the video, bottom centre inside safe
  margins, two lines at most (long lines split into two of even width), italics kept. The font
  comes with the video's fonts (id 80000), its licence on the Licences page. Text in a script
  the font doesn't cover, such as Japanese, stays plain. The WebVTT is still served, and the
  track is still marked machine-made. Nothing new is stored.
