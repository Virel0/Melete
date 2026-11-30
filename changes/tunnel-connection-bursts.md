### Fixed

- A device opening several connections at once through Melete's own tunnel, as an app's page
  of covers does, no longer has some of them refused. Melete kept four ready for new
  connections and made more only once it had read every packet waiting, so the fifth and later
  of a burst were turned away and their requests failed.
