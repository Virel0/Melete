Decision: Also try Pieria for 96 kHz lossless stereo and 5.1 when
the track and the fresh probe agree on the exact speaker arrangement.
Require a known 16- or 24-bit depth and the same plain TrueHD or DTS-HD
Master Audio metadata and filter checks as at 48 kHz. Require 48 kHz
AAC output and keep the existing preflight and fallback.

Why: The source clock can be twice the output rate. The host helper can
now resample these layouts during an independent cut. The saved track
has no rate, so use the selected stream of the opened source. This does
not select an object track or change a dialogue or loudness filter.

Date: 2026-12-26
