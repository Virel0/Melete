Decision: An admin may request a local Tailscale check during a direct-device
preview when the operator supplies an absolute MELETE_TAILSCALE_CLI path.
Ask for status without peers using fixed arguments and a cleared environment.
Limit the check to one process, two seconds and 128 KiB of accepted output.
Return a fixed status label and withhold the proposed rule if the requested
check cannot confirm the server address.

Why: A server IP can be stale even when it lies inside a Tailscale address
range. A local comparison can flag that mistake without contacting the
entered device, collecting peer lists or disclosing daemon output.
Reachability and account permissions need separate checks.

Date: 2026-12-21
