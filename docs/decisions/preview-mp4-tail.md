Decision: Use the video duration for the four-second cuts and the
final playlist entry of a converted MP4 preview. Both video and movie
must be between one second and four hours. The movie may exceed the
picture by up to a millisecond with no audio. With a copied track,
accept a longer movie only when its duration matches that track and
the excess is at most 1024 audio samples. Allow mono or stereo AAC-LC
at 32, 44.1 or 48 kHz. Retain the existing helper, read and output limits.

Why: A movie header can round up the last picture or follow a slightly
longer audio track. Using the movie clock to count cuts can split the
last group at the wrong boundary. A video ending just before twelve
seconds still needs two cuts even if the soundtrack ends at twelve.
The helper can copy 32 kHz AAC without changing the mix or timing.

Date: 2026-12-28
