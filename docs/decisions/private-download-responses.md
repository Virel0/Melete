Decision: Give the admin download routes a no-store default and a no-referrer policy,
including when the login check refuses a request. Keep the existing no-store directive
on byte ranges.

Why: A listing can include private titles and a watch URL belongs to one login. A cached
refusal can also outlive the login that received it. Applying the headers around the admin
check covers early replies without buffering a stream.

Date: 2026-12-28
