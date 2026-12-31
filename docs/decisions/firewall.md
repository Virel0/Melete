Decision: Melete has a firewall of its own, off by default. While it's on, every connection Melete
opens to elsewhere (its HTTP clients' requests and each redirect, the proxy, SFTP, email, the
nameservers of a certificate's DNS challenge) has to be to an address an admin allowed for that
purpose; any other is refused before its name is looked up, and listed to be allowed. Addresses in
the settings aren't allowed by being set. A change takes the admin's password again, and so do
making someone an admin and resetting another admin's password while it's on. If the rules can't be
read, Melete doesn't start; `melete firewall off` still works then. The webhook's host is kept and
shown only as "the webhook", as it can tell whose it is: the rules hold a hash of it, which only
someone who guesses the host can check.

Why: Someone who gets hold of an admin's session could otherwise point a webhook or an indexer at a
server of theirs; with this they'd need the password too. Asking for it only when changing the
firewall wasn't enough: a session could make a second admin, whose password it knows. A separate
container with a firewall would hold even a Melete that was taken over, but it needs rights and
setup few would give it, and couldn't tell what a request is for. Allowing a host allows all of it:
on one many people share, such as a public alert service, a session can still pick another topic.
Not held either: other containers, the tunnel's own traffic, and code running inside Melete.

Date: 2026-12-31
