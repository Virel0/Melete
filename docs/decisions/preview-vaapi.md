Decision: A Linux server built with the pieria feature can set
MELETE_PIERIA_PREVIEW_API=vaapi and restart to request VA-API decoding
and encoding on its existing optional MP4 preview conversions. The unset
and unrecognized settings use the CPU. The player cannot select a device
or change this setting. Keep the same trusted MELETE_PIERIA_PREVIEW helper,
quality ceiling, source restrictions and authentication checks.
Choose a Pieria build supporting transcode-source with explicit VA-API
scaling and bit-depth conversion. The service account must already have
access to the intended render device. Melete grants no device permissions
and sends no environment or source path.

Try the CPU once only when the hardware command closes the protocol
between messages, exits as unsupported (4) and leaves its HLS directory
empty. Recheck the login and use a new private directory. Both attempts
share one conversion slot, the 45-second request deadline, and one
conversion allowance of 256 MiB and 65,536 reads. The preceding probe
keeps its own read limits. Other failures including driver errors, invalid
input, timeouts, partial output and lost access do not trigger a CPU retry.

Why: Hardware can relieve a small server's CPU during remote playback.
Unsupported hardware still costs time and may cause repeated reads, so
require the operator to opt in and keep that cost within one cut's limits.

Date: 2026-12-26
