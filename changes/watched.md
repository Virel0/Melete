### Added

- Every change is now watched from outside: the container is started as `compose.yaml` starts it,
  used, and must have contacted nothing with nothing turned on, only listed addresses with services
  on, and changed nothing in the library ([what Melete promises](docs/PROMISES.md)).
