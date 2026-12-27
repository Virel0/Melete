Decision: Extend the [normal stereo mix](pieria-stereo-mix.md) to plain
DTS-HD Master Audio with three front speakers or quad(side). Require
matching channel count and positions, 16 or 24 bits, a fresh 48 kHz
probe and an explicit absence of DTS:X. Only use these inputs for a
normal stereo conversion. Pass `aac-mix30:INDEX` or `aac-mixquad:INDEX`
to the host helper and retain the existing output checks and fallback.

Why: The three-front bed carries dialogue at the centre and quad(side)
has distinct surround channels. Keeping the positions explicit prevents
2.1 and rear-quad layouts from being mistaken for those inputs. Both
mixes were checked against the ordinary stereo levels before encoding.

Check: Run the ignored master_audio_mixes_three_front test with a helper
that supports both selectors and the synthetic DTS fixtures. The test
uses AVC and HEVC copies, checks the audio and video, seeks in reverse
and revokes the playback link.

Date: 2026-12-25
