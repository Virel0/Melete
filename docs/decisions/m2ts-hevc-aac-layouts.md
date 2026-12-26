Decision: Accept the six fixed AAC LC layouts from mono through 5.1 for
HEVC M2TS library copy. Require an unchanged soundtrack within the
player's channel limit. Verify the AAC channel count, sample rate and
fixed layout in the returned initialization map. Keep the existing
stereo requirement for AVC transport output.

Why: A count of four could mean three front speakers and a centre
surround, or quad. Only the first has the matching fixed AAC configuration.
The stored layout, newly opened source and map must agree. Refuse
a missing or conflicting signal. A request for fewer channels still
requires conversion. Preserve the normal default of two channels.

Check: Request an HDR10 movie with three front speakers first at the
default limit and then with three channels enabled. Decode the final,
opening and middle parts, compare the map layout, and revoke access.

Date: 2026-12-26
