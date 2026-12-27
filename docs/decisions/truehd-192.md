Decision: Let an opened 192 kHz TrueHD track try the existing 48 kHz
AAC route when the saved and opened tracks agree on stereo or 5.1.
Keep the bit depth, speaker mask, object, audio filter, initialization
and preflight checks. Keep DTS-HD at its existing rates.

Why: The helper can now perform four-to-one resampling for those
TrueHD presentations. A helper without this capability can refuse
the cut and let Melete use its existing fallback.

Date: 2026-12-26
