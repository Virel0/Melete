# Reaching Melete from outside

Melete doesn't open anything to the internet itself, unless you turn on its own tunnel for
watch party guests and household devices (sections 6 and 7). A VPS in front can carry HTTPS
that only Melete reads (section 8). You choose the ways in, and
Melete tells them apart by the address each connection comes from, opening only what you've
listed for each (decision 76). A common setup is two ways in, besides home:

- **WireGuard for your own devices.** A WireGuard server on the media server's host. Phones and
  laptops connect to it and reach Melete as if they were at home: video, music, everything.
- **A reverse proxy on a VPS for the rest.** Caddy or nginx on a small VPS holds a public HTTPS
  address (say `music.example.org`) and forwards to Melete through a WireGuard tunnel from the
  VPS to home. Nothing at home is open to the internet, and you choose what it carries: music
  and requests, for instance, while video stays on WireGuard.

Already using Tailscale? See [section 9](#9-tailscale-for-one-device) for direct access without a VPS.

All addresses below are examples. Pick your own ranges, as long as they don't clash with your
home network.

| What | Example |
|------|---------|
| Home network | `192.168.0.0/24` |
| WireGuard for your devices | `10.10.0.0/24`, the server at `10.10.0.1` |
| The tunnel to the VPS | `10.20.0.0/24`: the VPS at `10.20.0.1`, home at `10.20.0.2` |
| Melete | port `8100` on the media server |

## 1. WireGuard for your devices

On the media server's host (not in Melete's container), `/etc/wireguard/wg0.conf`:

```ini
[Interface]
Address = 10.10.0.1/24
ListenPort = 51820
PrivateKey = <the server's private key>

[Peer]
# A phone
PublicKey = <the phone's public key>
AllowedIPs = 10.10.0.2/32
```

Forward UDP port 51820 on your router to the media server, then `wg-quick up wg0` (and
`systemctl enable wg-quick@wg0`). On each device, the peer is the server's public key, your
home's public address and port as the endpoint, and `AllowedIPs = 10.10.0.1/32, 192.168.0.0/24`.
The apps then reach Melete at `http://192.168.0.10:8100` (the media server's home address) or
`http://10.10.0.1:8100`.

## 2. The tunnel from the VPS to home

The VPS listens and home connects out to it, so nothing at home needs opening for this.

On the VPS, `/etc/wireguard/wg0.conf`:

```ini
[Interface]
Address = 10.20.0.1/24
ListenPort = 51820
PrivateKey = <the VPS's private key>

[Peer]
# Home
PublicKey = <home's tunnel public key>
AllowedIPs = 10.20.0.2/32
```

At home, a second interface, `/etc/wireguard/wg1.conf`:

```ini
[Interface]
Address = 10.20.0.2/24
PrivateKey = <home's tunnel private key>

[Peer]
# The VPS
PublicKey = <the VPS's public key>
Endpoint = <the VPS's public address>:51820
AllowedIPs = 10.20.0.1/32
PersistentKeepalive = 25
```

The VPS then reaches Melete at `http://10.20.0.2:8100`, and Melete sees it come from `10.20.0.1`.

### Keeping the tunnel to what it's for

Whoever runs the VPS, or gets into it, can send anything down this tunnel. On the media
server, let through only what the VPS needs, with firewall rules that come and go with `wg1`.
Docker's published ports are filtered in the `DOCKER-USER` chain, and the host's own services
(SSH among them) in `INPUT`. In `wg1.conf`, under `[Interface]`, with Melete's HTTPS port
(section 8; the HTTP port `8100` instead, if the VPS reverse-proxies as in section 3):

```ini
PostUp = iptables -I DOCKER-USER -i %i -j DROP
PostUp = iptables -I DOCKER-USER -i %i -p tcp --dport 8443 -j ACCEPT
PostUp = iptables -I DOCKER-USER -i %i -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT
PostUp = iptables -I INPUT -i %i -j DROP
PostUp = iptables -I INPUT -i %i -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT
PostDown = iptables -D DOCKER-USER -i %i -j DROP
PostDown = iptables -D DOCKER-USER -i %i -p tcp --dport 8443 -j ACCEPT
PostDown = iptables -D DOCKER-USER -i %i -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT
PostDown = iptables -D INPUT -i %i -j DROP
PostDown = iptables -D INPUT -i %i -m conntrack --ctstate ESTABLISHED,RELATED -j ACCEPT
```

Each `-I` goes to the top of its chain, ahead of any rule already there, so they end up in
the opposite order: answers to connections already made, then (for Docker) Melete's port,
then nothing else. `DOCKER-USER` sees the container's port, after Docker's port mapping;
Melete's compose files publish each port as itself, so it's the same number. `DOCKER-USER` only exists once Docker has started, so start
`wg1` after it (`systemctl edit wg-quick@wg1`, with `After=docker.service` under `[Unit]`).
With `network_mode: host` (section 5), Docker's chain isn't used: add
`PostUp = iptables -I INPUT -i %i -p tcp --dport 8443 -j ACCEPT` (and its `PostDown`) after the
two `INPUT` lines, so it lands above the drop.

To check, from the VPS: Melete's port answers, and the plain HTTP port and SSH time out.

```sh
nc -zv -w 5 10.20.0.2 8443   # succeeded
nc -zv -w 5 10.20.0.2 8100   # timed out
nc -zv -w 5 10.20.0.2 22     # timed out
```

## 3. The reverse proxy on the VPS

Point `music.example.org` at the VPS. Either proxy gets a certificate for it and forwards to
Melete through the tunnel. Melete takes uploads of up to 32 MB (Aoide's sync), keeps live
updates open as long-lived event streams, and streams music, so the proxy must let all three
through.

### Caddy

`/etc/caddy/Caddyfile`:

```caddy
music.example.org {
	request_body {
		max_size 32MB
	}
	reverse_proxy 10.20.0.2:8100 {
		# Live updates are sent as they happen, not buffered.
		flush_interval -1
	}
}
```

Caddy gets the certificate itself and sends `X-Forwarded-For` and `X-Forwarded-Proto` on its own.

### nginx

With a certificate from certbot (`certbot --nginx -d music.example.org`), a server block:

```nginx
server {
    listen 443 ssl;
    server_name music.example.org;
    # ssl_certificate and ssl_certificate_key as certbot writes them

    client_max_body_size 32m;

    location / {
        proxy_pass http://10.20.0.2:8100;
        proxy_http_version 1.1;
        proxy_set_header Host $host;
        proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
        proxy_set_header X-Forwarded-Proto $scheme;
        # Live updates and streams are sent as they happen, and may stay open a long time.
        proxy_buffering off;
        proxy_read_timeout 1h;
    }
}
```

## 4. Telling Melete

In `.env`:

```sh
MELETE_WAYS_IN=home 192.168.0.0/24 all; wireguard 10.10.0.0/24 all max=8M; vps 10.20.0.1 music,requests
MELETE_TRUSTED_PROXIES=10.20.0.1
```

- `MELETE_WAYS_IN` lists each way in: a name, its addresses or ranges (comma-separated), and what
  it opens: any of `video`, `music`, `requests` and `admin` (comma-separated), or `all`.
  Optionally, a video limit: `max=` and bits per second with `k`, `M` or `G` (`max=8M`), for a
  way whose upload is limited.
  - A file over the limit isn't sent as it is through that way (playing or downloading it);
    the apps are told the limit and ask for a conversion, which is held to it (the video gets
    the limit less 384 kbit/s for the sound). Music isn't affected.
  - The limit is the way's, whatever the app's quality setting says. `/api/v1/speedtest`
    still measures what the connection really carries.
  - **video**: browsing movies and series, playing and streaming them; and books, comics and
    audiobooks, for the reader apps.
  - **music**: the music library, playing it, and everything the Aoide apps sync.
  - **requests**: asking for things, following them, importing playlists.
  - **admin**: settings, Wanted, downloads, users, approving requests.
  - Signing in, your own account (with your own history, stats, rankings and Replay, whatever
    they're of) and the household's web page go through every way that opens
    any of `video`, `music`, `requests` or `admin`. A way that opens only `party`, for watch
    party guests who never sign in, serves the guests' page and only the files it loads, and
    answers everything else with a bare 404: nothing to sign in to, and nothing of the
    household's page or of the way's name. With the
    example above, signing in at `music.example.org` works, music and requests work, and
    asking for a video or an admin page says it isn't open through that way.
  - Once it's set, an address in none of the ways reaches nothing. Leave it empty and every
    address reaches everything, as before.
- `MELETE_TRUSTED_PROXIES` lists the proxies whose word on who the client is Melete takes (from
  `X-Forwarded-For`). Without it, every visitor through the VPS looks like the VPS to Melete:
  a few wrong passwords from one of them would lock everyone out of that account for 15
  minutes. Only list proxies you run; anyone else could claim to be anyone.
- The ways in go by the address each connection comes from, which for everyone through the VPS
  is the VPS's, never by what the VPS says of the client (`X-Forwarded-For`, or the PROXY
  header in section 8; those are only for sign-in limits and the log). So whoever reaches the
  VPS, from anywhere, gets what the `vps` way opens: that's the point of a relay. When a way
  that takes in a trusted proxy's address opens any of `video`, `music`, `requests` or
  `admin`, Melete says so at startup and in admin health, under System
  (`proxy_way_opens_household`), as a reminder: for a relay meant for watch party guests
  alone, open only `party` through it.

Restart Melete (`docker compose up -d`) after changing either.

## 5. Checking it

Melete has to see each connection's real address. Docker's published ports normally keep it for
traffic arriving over WireGuard or the home network, but some setups (Docker's userland proxy
for IPv6, for instance) replace it with Docker's own, and then every connection looks alike.

To check, list only one way in, say `home 192.168.0.0/24 all`, and open Melete over WireGuard.
It should refuse you, and its log (`docker logs melete`) says which address it saw:

```
refused by the ways in peer=10.10.0.2 path=/api/v1/me why="this address isn't one of Melete's ways in"
```

If `peer` is your device's WireGuard address, it works; put the full list back. If it's a Docker
address (`172.x.x.x`), Melete can't tell the ways apart as it runs. Running it with
`network_mode: host` keeps the addresses.

## 6. Melete's own tunnel, for watch party guests

A friend who isn't at home can join a watch party through a WireGuard tunnel that Melete runs
itself: no WireGuard on the router or the host, and no extra privileges for the container, only
one published UDP port. It's off unless the port is set. Each guest gets a one-off WireGuard
config, and through it they reach their party and nothing else: no other part of Melete, and
nothing on the home network, the host or the internet.

In `.env`:

```sh
COMPOSE_FILE=compose.yaml:compose.tunnel.yaml
MELETE_TUNNEL_PORT=51820
MELETE_TUNNEL_ENDPOINT=melete.example
```

- `compose.tunnel.yaml` publishes the port and hands Melete these settings.
- `MELETE_TUNNEL_PORT` is the UDP port Melete listens on, published as the same port on the
  host. Forward it on the router like any other port.
- `MELETE_TUNNEL_ENDPOINT` is where guests reach that port from outside: a host name or
  address, with `:port` when it differs from `MELETE_TUNNEL_PORT`. It goes into each guest's
  config. It can be set in Settings instead (Outside services, Melete's own tunnel), as can
  `MELETE_TUNNEL_NET`; set in `.env`, they win. Melete reads them when it starts.
- `MELETE_TUNNEL_NET` is the range inside the tunnel, `10.73.0.0/24` unless set. Melete has its
  first address (`10.73.0.1`), guests and household devices (section 7) the rest. Pick a
  private range unlikely to be a guest's own home network.
- With ways in set (`MELETE_WAYS_IN`), add one for the range that opens `party`, such as
  `guests 10.73.0.0/24 party`; without it, the ways in refuse the tunnel. Whatever the ways
  say, a guest's tunnel reaches the party's routes and the web page, and nothing else; through
  a way that opens only `party`, that page is the guests' own.

Then, from a device in the party, `POST /api/v1/watch-parties/{id}/tunnel-invites` makes an
invite as `…/invites` does, with a WireGuard config for the guest (`wireguard_config`, shown
once). The guest imports it into a WireGuard app and opens the invite's link at Melete's tunnel
address, `http://10.73.0.1/g/…#/guest/…`. Their peer ends when the invite runs out unused, or
when they leave, are sent away or the party ends, and with a restart. Each household member
may have five tunnel invites to a party that no guest has used yet. A tunnel connection on
which nothing moves for a minute is closed.

## 7. Melete's own tunnel, for household devices

The same tunnel also takes the household's own devices, for when they're away from home. Each
device is one person's, kept across restarts with the same address, and removed on its own.
Set the tunnel up as in section 6, then add devices under **Settings → Your account → My
devices**, or from an app (`POST /api/v1/tunnel/devices`).

- Each device reaches signing in, its owner's own account and the web page, plus the parts it's
  given: **Full** (everything its owner can reach), **Video app** (video and requests), **Music
  app** (music and requests), or parts chosen one by one. Admin pages still need an admin.
- Every signed-in request through a device must be its owner's: someone else's sign-in through
  it is refused.
- An app that makes its own WireGuard key sends only its public key, so the private key never
  leaves the device. Without one, Melete makes the key pair and shows the whole config once,
  to import into the WireGuard app: scanned as a QR code, opened as a downloaded file, or
  pasted in. Either way, the preshared key is shown once.
- `GET /api/v1/tunnel/devices` says where Melete answers through the tunnel (`server`, such as
  `http://10.73.0.1`), so an app can turn there when Melete's usual address doesn't answer.
- Each person may have 10 devices. Removing one, or deleting its owner, cuts it off at once.
- With ways in set (`MELETE_WAYS_IN`), the way for the tunnel's range must open the parts the
  devices need as well as `party`: replace section 6's `guests 10.73.0.0/24 party` with, say,
  `tunnel 10.73.0.0/24 video,music,requests,party`. A device then reaches what both the way
  and the device open, and a guest still reaches their party alone.
- Admins see every peer on the tunnel, devices and guests, under **Manage → System → Tunnel**:
  who it is, whether it's connected, its data and connections, what it's doing and, only while
  it's connected, the outside address it connects from (never kept). **Remove** there cuts any
  peer off at once; a device is deleted, and a guest leaves their party.

## 8. HTTPS through the VPS, read by Melete alone

With section 3, HTTPS ends on the VPS, so whoever runs the VPS could read what passes through
it, sign-ins included. Instead, the VPS can pass each connection through as it is, still
encrypted, and Melete serves HTTPS itself with a certificate only it holds. The VPS then sees
that someone connects, from where, when and how much, and the name they asked for, but nothing
inside.

### The certificate, at home

Get the certificate at home, not on the VPS: a certificate the VPS holds would let it read
everything again. Melete can get it and renew it itself (next part), or you can get one with
certbot. With certbot's DNS challenge, nothing needs
opening at home: `certbot certonly --manual --preferred-challenges dns -d watch.example.org`,
or a DNS plugin for your provider so renewals run on their own. Certificates are public:
every one issued is listed in Certificate Transparency logs, name included.

Let's Encrypt checks a DNS challenge from several places, and the extra ones (its secondary
validation) can take a few minutes to see a new TXT record, well after your own provider's
nameservers answer it. If validation fails while the record looks right to you, wait longer
before letting it look: with `--manual`, a few minutes after the record shows before you press
Enter; with a DNS plugin, its propagation setting (`--dns-<provider>-propagation-seconds 300`
for certbot's plugins that have one).

Melete runs as its own user (`10001` unless `MELETE_USER` says otherwise), and certbot keeps
the key readable by root alone, so copy both files into a folder of their own after each
renewal, with a deploy hook:

```sh
certbot certonly --manual --preferred-challenges dns -d watch.example.org \
  --deploy-hook 'install -m 640 -g 10001 "$RENEWED_LINEAGE"/fullchain.pem "$RENEWED_LINEAGE"/privkey.pem /path/to/melete-tls/'
```

Melete reads a renewed certificate within 10 minutes, with no restart.

### Or let Melete get the certificate

Melete can get the certificate from Let's Encrypt and renew it itself, off until it's set up
under **Manage → System → Outside services → Certificates**. It proves the domain with the DNS
challenge through deSEC: it sets a TXT record at `_acme-challenge.example.org` with deSEC's
API, waits until deSEC's own nameservers answer it, then two minutes more (**Wait after deSEC
answers**: Let's Encrypt checks from several places, and some can still miss the record for a
while), lets Let's Encrypt look, and removes it again.
Nothing needs opening at home, and it works before the VPS is set up.

- The certificate is a wildcard, `*.example.org`, with `example.org` itself. Certificate
  Transparency logs then list only those, not the name Melete is reached at.
- In deSEC's Token management, make a token for Melete and scope it with a policy to the
  `_acme-challenge` TXT record under the domain alone (recommended: it can then change
  nothing else in the zone). Its **Test** adds a value there and takes it out
  again, without asking for a certificate.
- Start on the **staging server** (the default): its certificates aren't trusted by browsers,
  but a first try can't run into Let's Encrypt's rate limits. Once a staging certificate comes
  through (**Get one now** shows it), switch to Let's Encrypt itself, and save. **Get one now**
  is refused for 15 minutes after each use, and while the certificate in use is less than a
  day old and from the same server: each certificate counts against Let's Encrypt's weekly
  limit on duplicates.
- Use `compose.tls-acme.yaml` instead of `compose.tls.yaml` below: it sets `MELETE_TLS_BIND`
  and no certificate files, which Melete refuses beside Certificates. Leave out
  `MELETE_TLS_CERT_DIR`. It can be in place before Certificates is turned on: HTTPS then
  starts with a stand-in certificate no browser trusts (the log says so), and takes up the one
  Certificates gets, with no restart. The certificate and key are kept in the config folder, under `acme/`
  (the key readable by Melete's user alone), and backups leave them out.
- Melete renews at the time Let's Encrypt's renewal information suggests, else two-thirds
  through the certificate's life, and takes the new one up at once. If renewing fails, it tries
  again later and later, and tells admins through Alerts (webhook or email), saying when the
  certificate in use runs out; set one of those up, as Let's Encrypt no longer sends expiry
  emails. It says so again once a renewal works.
- The Certificates page shows the ACME account's URI, with CAA records to add at deSEC, such as
  `example.org. CAA 0 issue "letsencrypt.org; accounturi=https://acme-v02.api.letsencrypt.org/acme/acct/123"`
  (and the same with `issuewild`): Let's Encrypt then issues certificates for the domain to
  Melete's account alone. The staging server's account is another one.
- **Or the TLS-ALPN challenge**, for a setup that wants no DNS token on the server: choose
  **TLS-ALPN** as the challenge, and set the domain to the exact name Melete is reached at,
  `watch.example.org`. When a certificate is asked for, Let's Encrypt connects to that name on
  port 443, through the VPS passing HTTPS on (and its PROXY header, which Melete reads first as
  for any client), offering only `acme-tls/1`; Melete's HTTPS answers with a certificate made
  for that check alone, only while the order waits, and serves nothing on that connection.
  `MELETE_TLS_BIND` (here `compose.tls-acme.yaml`) and the VPS's passthrough must be in place
  first. The trade: a wildcard can't be proved this way, so the certificate is for the exact
  name, which Certificate Transparency logs then list; with DNS they list only the wildcard.
  Nothing is sent to deSEC, and the Test says there's nothing to try before a certificate is
  asked for. The CAA record to add is then the `issue` one alone. **Get one now**'s limits and
  the waits after a failed renewal are the same as with DNS.
- What leaves the server: the domain's names, to Let's Encrypt and to deSEC; the challenge's
  TXT values, to deSEC (anyone can look the record up while it's there); the deSEC token, to
  deSEC alone. No email goes to Let's Encrypt unless you set one. Turning it on agrees to Let's
  Encrypt's Subscriber Agreement.

### Telling Melete

In `.env`, beside section 4's settings:

```sh
COMPOSE_FILE=compose.yaml:compose.tls.yaml
MELETE_TLS_PORT=8443
MELETE_TLS_CERT_DIR=/path/to/melete-tls
MELETE_TLS_PROXY_PROTOCOL=on
MELETE_TRUSTED_PROXIES=10.20.0.1
MELETE_WAYS_IN=home 192.168.0.0/24 all; vps 10.20.0.1 party
```

- `compose.tls.yaml` publishes `MELETE_TLS_PORT` and mounts the certificate's folder read only
  (with Certificates on, `compose.tls-acme.yaml` publishes the port alone).
  The files are `fullchain.pem` and `privkey.pem` unless `MELETE_TLS_CERT_FILE` and
  `MELETE_TLS_KEY_FILE` name others. With Melete's own tunnel as well, list both:
  `COMPOSE_FILE=compose.yaml:compose.tunnel.yaml:compose.tls.yaml`.
- Plain HTTP stays on port 8100 for home and WireGuard.
- `MELETE_TLS_PROXY_PROTOCOL=on` (or Settings, Outside services, HTTPS; kept there, it's
  ignored while HTTPS is off, and System status says so): a connection passed through arrives
  from the VPS, and Melete
  can't read `X-Forwarded-For` inside it, so the VPS says who each client is in a PROXY
  protocol header ahead of the encryption. Without it, every visitor through the VPS looks
  like the VPS: a few wrong passwords from one of them would lock everyone else out of that
  account for 15 minutes. The header is believed only from `MELETE_TRUSTED_PROXIES`, and a
  connection from one of them that doesn't start with one is refused, so turn it on at both
  ends together.
- The ways in still go by the connection's own address, the VPS's, not the client's from the
  PROXY header: anyone the VPS passes through gets what its way opens, wherever they are. So
  `vps 10.20.0.1 party` opens watch parties' guest routes alone through it, and the guests'
  page. Signing in
  doesn't go through a way that opens only `party`: strangers find no sign-in page there, and
  anything but an invite that still works shows them one line saying the link doesn't work. A
  way that also opens `music` or `requests` opens signing in too, encrypted to Melete like
  everything else; that's where the PROXY protocol matters most.
- Under **Manage → System → Outside services → Watch party guests**, set the address guests
  reach Melete at, `https://watch.example.org`, so invite links begin with it.

### The VPS

Point `watch.example.org` at the VPS, and pass port 443 through to Melete's HTTPS port over
the tunnel home. With nginx's stream module (on Debian and Ubuntu, `libnginx-mod-stream`), at
the top level of `/etc/nginx/nginx.conf`, not inside `http`:

```nginx
stream {
    server {
        listen 443;
        proxy_pass 10.20.0.2:8443;
        proxy_protocol on;
    }
}
```

Or with HAProxy:

```haproxy
frontend https
    mode tcp
    bind :443
    default_backend melete

backend melete
    mode tcp
    server home 10.20.0.2:8443 send-proxy-v2
```

If the same VPS also serves section 3's name on 443, nginx can tell the two apart by the name
asked for, without decrypting anything: `ssl_preread on;` and a `map $ssl_preread_server_name`
choosing between Melete's HTTPS port and the `http` server, moved to another local port.

### Checking it

`curl -v https://watch.example.org/api/v1/health` from outside answers, and the certificate it
shows is the one at home. No certificate for `watch.example.org` is on the VPS.

## 9. Tailscale for one device

Use this when both Melete's host and the playback device are already on your tailnet.
Melete's own WireGuard tunnel can stay off.

1. In Tailscale, restrict who can connect to the server's Melete port. Keep the host
   firewall restricted to the intended interfaces and sources. Check that traffic reaches
   Melete directly with the original device address. Leave public port forwarding off.
2. From a working admin connection, open **Manage → System → Tunnel → Tailscale**.
   On the playback device, choose **Use this device’s connection** to preview the
   address Melete sees on the incoming connection. To check a different device,
   enter its Tailscale IP manually. Enter the server IP of the same family (IPv4 or
   IPv6), or use the optional local check below. Set the port already serving Melete,
   choose music, video or both, and optionally cap video in Mbps. Choose **Check access**.
3. Review which parts the running network rules open for that address. The peer check
   compares the current browser connection with the entered device IP. A mismatch is
   expected when checking a phone from your laptop. This checks neither connectivity
   nor Tailscale membership. Normal Melete sign-in and account permissions still apply.
4. To use the suggestion, back up your configuration and add the entry to
   `MELETE_WAYS_IN` in `.env`. Keep an admin route you can reach. Enabling these
   rules for the first time blocks unlisted remote addresses. Put the device entry
   before any broader match. The first matching rule wins.

```ini
MELETE_WAYS_IN=home 192.168.0.0/24 all; tailscale-1 100.84.7.2 video,music max=8M
```

5. Restart Melete with the updated environment. Test your admin route and sign in from
   the device using the server's Tailscale address and configured protocol, for example
   `http://100.84.7.1:8100` inside the tunnel. A client using IPv6 needs its own matching
   IPv6 rule. Restore the previous environment and restart to undo. Remove obsolete
   rules when devices leave the tailnet.

### Checking a proxy or container

The automatic device choice uses the TCP peer because that is the address
Melete checks for network access. Forwarding and identity headers can prevent
automatic selection. Their values never supply a device IP. The preview
describes the connection without returning a proxy address or forwarding chain.

- **Direct connection.** Compare the suggested IP with the device's own
  Tailscale IP. An unmarked proxy or address translation can hide the
  device even if the address looks right. Do not use a shared gateway as
  the device. A media-only rule can also block your own admin access.
- **Trusted proxy or signs of forwarding.** Enter the device IP manually
  to model a future direct connection. The rule cannot distinguish devices
  behind a shared proxy. Check the proxy's own access policy.
- **Local address or other network.** A container bridge or userspace
  tunnel can replace the original source. Compare the device's direct
  path with the proxy path before changing any rules. Keep container
  privileges and port exposure unchanged while diagnosing.

**Direct connections only.** A proxy or subnet router can obscure the source. A
loopback proxy can make requests appear local and exempt from network restrictions.
This recipe does not cover Serve or Funnel. Never add personal devices to
`MELETE_TRUSTED_PROXIES`. The preview withholds the suggestion for a trusted
proxy address and for a matching peer that appears to forward requests.
[Tailscale IP ranges](https://tailscale.com/docs/concepts/tailscale-ip-addresses)
can overlap other networks. Check the
[reserved addresses](https://tailscale.com/docs/reference/reserved-ip-addresses)
and use the actual device IP. Keep network restrictions in place even with a rule.

### Optional local Tailscale check

The preview works without a Tailscale program in Melete's environment. For a
local daemon check, set `MELETE_TAILSCALE_CLI` to the absolute path of the
trusted Tailscale executable on the server, such as `/usr/bin/tailscale`, and
restart Melete. Use an executable and directory that viewers and downloads
cannot modify. Leave this setting unset to disable the check.

Under **Manage → System → Tunnel → Tailscale**, enter the device IP and choose
**Also check Tailscale on the server**. Leave the server IP blank and select
**Check access** to find the server address. Melete requires one eligible
address of the same IP version as the device. With multiple addresses of that
version, enter the server IP manually. The local check then verifies the exact
address you entered. A match means that the daemon reports running with that IP.

If automatic selection fails, follow the message in the preview. For example,
sign in on the server or ask the tailnet administrator to approve the server.
Melete never shows a sign-in link or lists possible server IPs on failure.

The browser's direct peer check is separate. Sign in from the intended device
to test the real connection, port, network policy and firewall.

A stopped daemon, pending approval or sign-in, unavailable CLI, or address
mismatch withholds the suggested rule when the check was requested. If Melete
runs in a container without access to the host's daemon, use the manual preview.
Keep the container unprivileged. Avoid exposing a control socket to the
container just for this diagnostic.

**Privacy.** The preview sends the entered addresses in a POST body to your own Melete
server and saves neither input. The optional local check runs
[`tailscale status --json --peers=false`](https://github.com/tailscale/tailscale/blob/main/cmd/tailscale/cli/status.go)
without request arguments, inherited environment, or a fallback to full status.
The CLI's output can include private node details. Melete reads at most 128 KiB
plus one overflow byte, discards diagnostics and returns a fixed status label. When you request
discovery, the preview also shows the selected server address with its port. It allows one check at a time with a two-second timeout. Melete never
probes the submitted addresses or enrolls a device. Keep request body logging
off at intermediaries. A rule you apply stores the address in your configuration.
Normal connection and refusal logs can contain peer IPs.

## What each way shows to whom

- Over WireGuard, traffic is encrypted end to end between your device and home.
- Through the VPS as in section 3, the tunnel to home is encrypted, but HTTPS ends on the VPS:
  whoever runs the VPS could see what passes through it, sign-ins included. Open through it
  only what you'd trust it with.
- Through the VPS passing HTTPS through (section 8), only Melete can read what passes; the VPS
  sees who connects, when, how much, and the name asked for.
- Nothing here sends anything to anyone else; Melete itself is still the only thing at home
  talking to the proxy.
- Through Melete's own tunnel, traffic is encrypted between the guest's device and Melete
  itself. The guest's config holds their own key, so treat it as you'd treat the invite: send it
  only to them. A household device's config made by Melete holds that device's key in the same
  way: keep it to that device.
