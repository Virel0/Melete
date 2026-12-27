Decision: Offer admins a dry run against the active ways in for a single Tailscale
device. Accept literal addresses, compare only the direct peer, and suggest an
exact-address media rule. Leave activation in the existing environment configuration.

Why: Existing tailnets can use normal Melete authentication without giving Melete
control of a tailnet or revealing its inventory. IP addresses can overlap. Device
access requires network controls and an admin can review the order of rules and
preserve a working admin route before applying changes.

Date: 2026-12-21
