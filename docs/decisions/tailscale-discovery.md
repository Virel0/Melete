Decision: When automatic address selection fails, give the admin one
fixed next step in the existing conflict response. Use the same local
status snapshot and state labels as the manual address check. Keep the
suggested rule and all addresses out of the failure response.

Why: Entering an address cannot start a stopped daemon or approve a
server. Sending raw output could reveal a sign-in link, account or host
name. Unknown states and malformed output get a generic message.

Date: 2026-12-28
