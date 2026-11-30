### Fixed

- Melete's own tunnel is much faster over Wi-Fi and mobile data. It sent each answer as fast
  as it could, all at once, and a link that dropped part of it held that answer for a second or
  more each time until it was sent again. It now slows down when packets are lost, as the
  devices' own TCP does.
