Decision: Use only the incoming TCP peer for an explicit current-device
preview. Refuse automatic selection for loopback, unsupported addresses,
configured proxies or signs of forwarding. Keep manual previews available.

Why: Melete applies network permissions to the connection address. A proxy
or userspace tunnel can hide the playback device. Trusting a forwarded
address or suggesting a shared address could give a misleading preview.
The response reports a connection category without listing hops or
request headers. This does not change sign-in or rule enforcement.

Date: 2026-12-26
