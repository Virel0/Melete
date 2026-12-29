Decision: On Linux with the pieria feature, opt into listening cues by
setting MELETE_PIERIA_AUDIO_CHECK to the absolute path of a trusted
local Pieria executable supporting audio-check. After normal verification
accepts one newly staged main video with nothing set aside, sample its
first audio stream. Start at zero, add a late sample for runtimes of
60 seconds or more and a middle sample from 90 seconds. The late window
starts at 90 percent of runtime or 30 seconds before the end, whichever
comes first. Up to three 30-second windows share one slot, one open file
and a five-second deadline. A failed check stops sampling and cannot
reject the import. Each reply is limited to 128 KiB.

Why: A quiet introduction can hide a glitch elsewhere. Show admins on
Downloads one listening suggestion per sample, preferring a timing or
sound change over a loud peak. Edits and peaks can be intentional and
decoder damage may include pre-roll. These short samples can miss faults.
Only fixed labels and validated times enter the suggestion. Nothing goes
into request progress, logs, the database or the download server. Keep
at most 32 recent entries in local memory per server configuration.
Cues stop showing after 24 hours. Unset the variable and restart to
disable checks and clear the entries. The helper gets no filename or
credentials but can read the entire regular file through /proc/self/fd/0.

Date: 2026-12-28
