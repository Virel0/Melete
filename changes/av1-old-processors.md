### Fixed

- AV1 offline copies and conversions on processors without AVX, such as many small PCs' Celerons:
  the encoder crashed there. They're made with its plain code, more slowly.
