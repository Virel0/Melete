"""Stands in for the internet: answers every DNS question with its own address, takes every
connection on the web's ports, and prints which names were asked for and connected to. Nothing is
ever answered beyond that, so no request gets further than the start of its TLS handshake."""

import json
import socket
import threading

ME = socket.gethostbyname(socket.gethostname())


def say(kind, name):
    print(json.dumps({"kind": kind, "name": name}), flush=True)


def question(packet):
    """The name a DNS packet asks for, the kind of record, and where the question ends."""
    labels, at = [], 12
    while packet[at]:
        labels.append(packet[at + 1 : at + 1 + packet[at]].decode("ascii", "replace"))
        at += 1 + packet[at]
    return ".".join(labels).lower(), int.from_bytes(packet[at + 1 : at + 3], "big"), at + 5


def dns():
    server = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    server.bind(("0.0.0.0", 53))
    while True:
        packet, sender = server.recvfrom(4096)
        try:
            name, record, end = question(packet)
        except IndexError:
            say("dns", "unreadable")
            continue
        say("dns", name)
        found = record == 1
        head = packet[:2] + b"\x81\x80\x00\x01" + (b"\x00\x01" if found else b"\x00\x00") + b"\0\0\0\0"
        address = b"\xc0\x0c\x00\x01\x00\x01\x00\x00\x00\x3c\x00\x04" + socket.inet_aton(ME)
        server.sendto(head + packet[12:end] + (address if found else b""), sender)


def server_name(hello):
    """The name in a TLS ClientHello, which is sent in the open."""
    at = 43
    at += 1 + hello[at]  # the session id
    at += 2 + int.from_bytes(hello[at : at + 2], "big")  # the ciphers
    at += 1 + hello[at] + 2  # the compressions, and the length of the extensions
    while at + 4 <= len(hello):
        kind, size = int.from_bytes(hello[at : at + 2], "big"), int.from_bytes(hello[at + 2 : at + 4], "big")
        if kind == 0:
            return hello[at + 9 : at + 4 + size].decode("ascii", "replace").lower()
        at += 4 + size
    return "no name"


def web(port):
    server = socket.create_server(("0.0.0.0", port))
    while True:
        connection, _ = server.accept()
        with connection:
            connection.settimeout(2)
            try:
                start = connection.recv(8192)
                while port == 443 and len(start) < 5 + int.from_bytes(start[3:5], "big"):
                    more = connection.recv(8192)
                    if not more:
                        break
                    start += more
                say("web", server_name(start) if port == 443 else "over plain http")
            except (OSError, IndexError):
                say("web", "unreadable")


for port in (80, 443):
    threading.Thread(target=web, args=(port,), daemon=True).start()
dns()
