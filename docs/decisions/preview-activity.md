Decision: Count delivery of nonempty data after the login check as
activity on that file choice. Keep the existing 30-minute idle limit.
An old response cannot revive an expired or evicted choice.

Why: A single range request can last longer than the idle window.
Measuring from the start of that request can break the next seek.
Only a timestamp is shared with the response. Each new range still
requires the original login and current file checks.

Date: 2026-12-23
