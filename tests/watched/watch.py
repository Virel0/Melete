#!/usr/bin/env python3
"""Runs the container as people run it and watches what it does.

Melete starts from the shipped compose.yaml with strace beside it, on a network that leads nowhere
but to a stand-in for the internet (outside.py). An admin signs in, every page the API has is
asked for, the libraries are scanned, films and songs are played and converted. Twice: with
nothing turned on, and with every outside service that needs no more than a switch or a key.

Then what it did is compared with what docs/PROMISES.md says:
- nothing turned on: no name is looked up and nothing outside is connected to;
- services on: every name is in docs/OUTSIDE-ADDRESSES.md;
- nothing but its own two folders is written to, and the library is the same to the byte, though
  its folders are mounted writable here;
- only the programs it says it uses are started.

    tests/watched/watch.py <the melete program, built for the container's Debian>

Needs docker with compose, and Python 3.11 or later. It can't see a service that is only contacted
after another one has answered, since nothing here answers.
"""

import hashlib
import json
import os
import pathlib
import re
import secrets
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
import urllib.error
import urllib.parse
import urllib.request
import zipfile

import test_seen
from seen import Seen

HERE = pathlib.Path(__file__).resolve().parent
ROOT = HERE.parent.parent
OUTSIDE = "172.31.251.2"
PROJECT = "melete-watched"
FFMPEG = "/usr/lib/jellyfin-ffmpeg/ffmpeg"

OWN_FOLDERS = ("/config", "/transcode")
ALSO_WRITTEN = {"/dev/null", "/dev/tty"}
PROGRAMS = {
    "/usr/bin/sleep",  # the wait for strace, before Melete starts
    "/usr/local/bin/melete",
    FFMPEG,
    "/usr/lib/jellyfin-ffmpeg/ffprobe",
    "/usr/bin/bsdtar",
}

# Everything that takes only a switch or a key. The keys are made up and only ever offered to
# outside.py, which ends every connection before anything is sent.
SERVICES = {
    "MELETE_TMDB_TOKEN": "",
    "MELETE_MUSICBRAINZ": "on",
    "MELETE_LISTENBRAINZ": "on",
    "MELETE_ARTIST_PORTRAITS": "on",
    "MELETE_DEEZER_SEARCH": "on",
    "MELETE_DEEZER_PICTURES": "on",
    "MELETE_COVERS_BY_NAME": "on",
    "MELETE_OPEN_LIBRARY": "on",
    "MELETE_MANGAUPDATES": "on",
    "MELETE_LYRICS": "lrclib",
    "MELETE_OPENSUBTITLES_KEY": "",
    "MELETE_OPENROUTER_KEY": "",
    "MELETE_DISCOVERY": "on",
}
# Of those, what this must see contacted: proof that the watching itself works.
EXPECTED = {
    "api.themoviedb.org", "musicbrainz.org", "api.deezer.com", "openlibrary.org",
    "api.mangaupdates.com", "lrclib.net",
}  # fmt: skip

wrong = []


def run(*command, **options):
    try:
        return subprocess.run(command, check=True, text=True, **options)
    except subprocess.CalledProcessError as error:
        sys.exit(f"{' '.join(command[:6])} … failed: {error.stderr or 'see above'}")


def fail(what):
    print(f"  WRONG: {what}")
    wrong.append(what)


def build(program, scratch):
    """The image from the Dockerfile, with this program in place of its build stage."""
    made = scratch / "build/src/target/release"
    made.mkdir(parents=True)
    run("strip", "-o", str(made / "melete"), str(program))  # a debug build is a gigabyte with its symbols
    run("docker", "build", "-q", "-t", "melete:watched",
        "--build-context", f"build={scratch / 'build'}", str(ROOT))  # fmt: skip
    run("docker", "build", "-q", "-t", "melete:watched-tools", str(HERE))


def make_library(library):
    """A film with subtitles, episodes, an album and a book, made with the image's ffmpeg."""
    for folder in ("movies/A Small Film (2001)", "shows/A Series/Season 01", "anime/A Cartoon/Season 01",
                   "music/An Artist/An Album (1999)", "books/An Author"):  # fmt: skip
        (library / folder).mkdir(parents=True)

    def ffmpeg(*arguments):
        run("docker", "run", "--rm", "--network", "none", "--user", f"{os.getuid()}:{os.getgid()}",
            "-v", f"{library}:/library", "-w", "/library", "--entrypoint", FFMPEG, "melete:watched",
            "-v", "error", "-nostdin", *arguments)  # fmt: skip

    film = "movies/A Small Film (2001)/A Small Film (2001).mkv"
    ffmpeg("-f", "lavfi", "-i", "testsrc2=s=640x360:r=24:d=20", "-f", "lavfi", "-i", "sine=440:d=20",
           "-c:v", "libx264", "-preset", "ultrafast", "-pix_fmt", "yuv420p", "-c:a", "ac3", film)  # fmt: skip
    (library / film).with_suffix(".en.srt").write_text("1\n00:00:01,000 --> 00:00:04,000\nHello.\n")
    for episode in ("shows/A Series/Season 01/A Series - S01E0{}.mkv", "anime/A Cartoon/Season 01/A Cartoon - S01E0{}.mkv"):
        for number in (1, 2):
            shutil.copy(library / film, library / episode.format(number))
    ffmpeg("-f", "lavfi", "-i", "sine=330:d=30", "-metadata", "artist=An Artist", "-metadata", "album=An Album",
           "-metadata", "title=A Song", "-metadata", "track=1", "-metadata", "date=1999",
           "music/An Artist/An Album (1999)/01 A Song.flac")  # fmt: skip
    with zipfile.ZipFile(library / "books/An Author/A Book.epub", "w") as book:
        book.writestr("mimetype", "application/epub+zip")
        book.writestr("META-INF/container.xml",
            '<container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles>'
            '<rootfile full-path="book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>')  # fmt: skip
        book.writestr("book.opf",
            '<package xmlns="http://www.idpf.org/2007/opf" version="3.0" unique-identifier="id"><metadata '
            'xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:identifier id="id">a-book</dc:identifier><dc:title>A Book'
            '</dc:title><dc:creator>An Author</dc:creator><dc:language>en</dc:language></metadata><manifest><item id="one" '
            'href="one.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="one"/></spine></package>')  # fmt: skip
        book.writestr("one.xhtml", '<html xmlns="http://www.w3.org/1999/xhtml"><head><title>One</title></head><body><p>Once.</p></body></html>')


def state(folder):
    """Every file and folder below this one: what's in it, how large, when changed, who may."""
    found = {}
    for path in sorted(folder.rglob("*")):
        about = path.lstat()
        content = hashlib.sha256(path.read_bytes()).hexdigest() if path.is_file() else ""
        found[str(path.relative_to(folder))] = (content, about.st_size, about.st_mtime_ns, about.st_mode)
    return found


class Melete:
    """The running container, and an admin of it."""

    def __init__(self, scratch, services):
        self.scratch = scratch
        self.services = services
        self.token = None
        self.answers = {}

    def compose(self, *command, **options):
        environment = {
            **{name: value for name, value in os.environ.items() if not name.startswith(("MELETE_", "COMPOSE_"))},
            "WATCHED": str(self.scratch),
            "WATCHED_SERVICES": str(self.scratch / "services.env"),
            "MELETE_USER": f"{os.getuid()}:{os.getgid()}",
            "MELETE_CONFIG_DIR": str(self.scratch / "config"),
            "MELETE_TRANSCODE_DIR": str(self.scratch / "transcode"),
            **{f"MELETE_{kind.upper()}_DIR": str(self.scratch / "library" / kind) for kind in ("movies", "shows", "anime", "music")},
            **{name: value for name, value in self.services.items()},
        }
        return run("docker", "compose", "-p", PROJECT, "--env-file", "/dev/null", "-f", str(ROOT / "compose.yaml"),
                   "-f", str(HERE / "compose.yaml"), *command, env=environment, **options)  # fmt: skip

    def __enter__(self):
        try:
            self.start()
        except BaseException:
            self.__exit__()
            raise
        return self

    def start(self):
        for name in ("config", "transcode", "trace", "watch"):
            shutil.rmtree(self.scratch / name, ignore_errors=True)
            (self.scratch / name).mkdir()
        (self.scratch / "resolv.conf").write_text(f"nameserver {OUTSIDE}\n")
        (self.scratch / "services.env").write_text("".join(f"{name}={value}\n" for name, value in self.services.items()))
        self.compose("up", "-d", "--quiet-pull", capture_output=True)
        for _ in range(100):
            if "attached" in self.compose("logs", "strace", capture_output=True).stdout:
                break
            time.sleep(0.2)
        else:
            sys.exit(f"strace didn't start: {self.compose('logs', 'strace', capture_output=True).stdout}")
        (self.scratch / "watch/ready").touch()
        found = json.loads(run("docker", "inspect", "melete-watched", capture_output=True).stdout)[0]
        self.address = next(iter(found["NetworkSettings"]["Networks"].values()))["IPAddress"]
        for mount in found["Mounts"]:
            if mount["Destination"].startswith("/media") and not mount["RW"]:
                sys.exit(f"{mount['Destination']} is read-only here, so this would prove nothing")

    def __exit__(self, *_):
        self.compose("down", "-t", "20", capture_output=True)

    def call(self, method, path, body=None, wait=20):
        """The status and the answer; one that never ends (a live feed) is read for a moment."""
        request = urllib.request.Request(
            f"http://{self.address}:8100{path}",
            method=method,
            data=None if body is None else json.dumps(body).encode(),
            headers={"content-type": "application/json", **({"authorization": f"Bearer {self.token}"} if self.token else {})},
        )
        try:
            with urllib.request.urlopen(request, timeout=wait) as answer:
                live = "event-stream" in answer.headers.get("content-type", "")
                content = b"" if live else answer.read()
                return answer.status, json.loads(content) if "json" in answer.headers.get("content-type", "") else content
        except urllib.error.HTTPError as error:
            return error.code, error.read()
        except TimeoutError:
            return "no answer in time", b""

    def must(self, method, path, body=None):
        status, answer = self.call(method, path, body)
        if status not in (200, 201, 202, 204):
            sys.exit(f"{method} {path} answered {status}: {answer[:300]}")
        return answer

    def sign_in(self):
        for _ in range(240):
            try:
                if self.call("GET", "/api/v1/openapi.json", wait=2)[0]:
                    break
            except OSError:
                time.sleep(0.5)
        else:
            sys.exit(self.compose("logs", "melete", capture_output=True).stdout[-3000:])
        said = self.compose("exec", "-T", "melete", "/usr/local/bin/melete", "user", "add", "watcher", "--admin", capture_output=True)
        password = re.search(r"Password: (\S+)", said.stdout + said.stderr)[1]
        self.token = self.must("POST", "/api/v1/auth/login", {"username": "watcher", "password": password, "device_name": "watch"})["token"]

    def scanned(self):
        """Scans, and waits until everything is found."""
        self.must("POST", "/api/v1/libraries/scan")
        for _ in range(240):
            movies, songs = (self.must("GET", f"/api/v1/{what}") for what in ("movies", "music/tracks"))
            if movies.get("total") and songs.get("total"):
                return
            time.sleep(0.5)
        sys.exit("the scan found nothing in two minutes\n" + self.compose("logs", "melete", capture_output=True).stdout[-3000:])

    def every_page(self):
        """Every GET there is, with the first ids and made-up words where it wants some."""
        contract = json.loads((ROOT / "src/api/openapi.json").read_text())
        shared = contract["components"]
        for path, operations in contract["paths"].items():
            if "get" not in operations:
                continue
            query = []
            for given in operations["get"].get("parameters", []) + operations.get("parameters", []):
                if "$ref" in given:
                    given = shared["parameters"][given["$ref"].rsplit("/", 1)[1]]
                schema = given.get("schema", {})
                if "$ref" in schema:
                    schema = shared["schemas"][schema["$ref"].rsplit("/", 1)[1]]
                value = schema["enum"][0] if "enum" in schema else "1" if schema.get("type") == "integer" else "small"
                if given["in"] == "path":
                    if given["name"] == "name" and "/libraries/" in path:
                        value = "movies"
                    path = path.replace(f"{{{given['name']}}}", "1" if given["name"] == "id" else str(value))
                elif given["in"] == "query" and (given.get("required") or given["name"] in ("q", "query")):
                    query.append(f"{given['name']}={value}")
            status, _ = self.call("GET", path + ("?" + "&".join(query) if query else ""))
            self.answers[status] = self.answers.get(status, 0) + 1

    def play(self):
        """A film as it is and converted, a song as it is and converted."""
        film = self.must("GET", "/api/v1/movies")["items"][0]["id"]
        file = self.must("GET", f"/api/v1/movies/{film}")["files"][0]["id"]
        self.must("GET", self.must("POST", f"/api/v1/files/{file}/play", {})["stream_url"])
        playlist = self.must("POST", f"/api/v1/files/{file}/transcode", {"max_height": 240})["playlist_url"]
        parts = [line for line in self.must("GET", playlist).decode().splitlines() if line and not line.startswith("#")]
        if len(parts) < 3:
            sys.exit(f"the converted film has {len(parts)} parts")
        for part in parts:
            self.must("GET", urllib.parse.urljoin(playlist, part))
        song = self.must("GET", "/api/v1/music/tracks")["items"][0]["id"]
        self.must("GET", self.must("POST", f"/api/v1/music/tracks/{song}/play", {})["stream_url"])
        self.must("PUT", f"/api/v1/files/{file}/progress", {"position_seconds": 5, "duration_seconds": 20})


def contract_names():
    """The names in docs/OUTSIDE-ADDRESSES.md, `*.` ones as a test of the ending."""
    rows = [line.split("|")[1] for line in (ROOT / "docs/OUTSIDE-ADDRESSES.md").read_text().splitlines() if line.startswith("| `")]
    return {name for row in rows for name in re.findall(r"`([^`]+)`", row)}


def listed(name, names):
    return name in names or any(known.startswith("*.") and name.endswith(known[1:]) for known in names)


def check(title, melete, before):
    print(f"\n{title}")
    asked = [json.loads(line) for line in melete.compose("logs", "--no-log-prefix", "outside", capture_output=True).stdout.splitlines()]
    names = {one["name"] for one in asked}
    seen = Seen()
    for trace in sorted((melete.scratch / "trace").iterdir()):
        with trace.open(errors="replace") as lines:
            for line in lines:
                seen.read(line)
    outside = {(address, port) for address, port in seen.reached if not (address.startswith("127.") or address == "::1")}
    print(f"  {seen.calls} calls read; pages answered: {dict(sorted(melete.answers.items(), key=str))}")
    print(f"  names asked for: {', '.join(sorted(names)) or 'none'}")
    print(f"  addresses connected to: {', '.join(f'{address}:{port}' for address, port in sorted(outside)) or 'none'}")
    print(f"  programs started: {', '.join(sorted(seen.started))}")

    if melete.services:
        for name in sorted(names):
            if not listed(name, contract_names()):
                fail(f"{name} isn't in docs/OUTSIDE-ADDRESSES.md")
        for name in sorted(EXPECTED - names):
            fail(f"{name} was never asked for, though its service is on")
        for address, port in sorted(outside):
            if address != OUTSIDE or port not in (53, 80, 443):
                fail(f"connected to {address}:{port}, an address no name led to")
    else:
        for name in sorted(names):
            fail(f"asked for {name} with nothing turned on")
        for address, port in sorted(outside):
            fail(f"connected to {address}:{port} with nothing turned on")

    for address, port in sorted(seen.bound):
        if port not in (0, 8100):
            fail(f"listens on {address}:{port}")
    for path, how in sorted(seen.changed.items()):
        own = any(path == folder or path.startswith(folder + "/") for folder in OWN_FOLDERS)
        if not own and path not in ALSO_WRITTEN:
            fail(f"{how} changed {path}")
    for path, how in sorted(seen.refused.items()):
        if path.startswith("/media"):
            fail(f"{how} tried to change {path}")
    for program in sorted(seen.started - PROGRAMS):
        fail(f"started {program}")
    if not {"/config/melete.db"} & set(seen.changed) or "/usr/local/bin/melete" not in seen.started:
        fail("the trace misses Melete opening its own database: the watching doesn't work")
    after = state(melete.scratch / "library")
    for path in sorted(set(before) | set(after)):
        if before.get(path) != after.get(path):
            fail(f"the library changed: {path}")
    print(f"  library: {len(after)} files and folders compared")


def main():
    if not unittest.TextTestRunner(verbosity=0).run(unittest.defaultTestLoader.loadTestsFromModule(test_seen)).wasSuccessful():
        sys.exit(1)
    program = pathlib.Path(sys.argv[1]).resolve()
    keys = {name: value or secrets.token_hex(16) for name, value in SERVICES.items()}
    with tempfile.TemporaryDirectory(prefix="melete-watched-", ignore_cleanup_errors=True) as folder:
        scratch = pathlib.Path(folder)
        build(program, scratch)
        make_library(scratch / "library")
        before = state(scratch / "library")
        for title, services in (("With nothing turned on", {}), ("With the outside services on", keys)):
            with Melete(scratch, services) as melete:
                melete.sign_in()
                melete.scanned()
                melete.play()
                melete.every_page()
                for library in ("movies", "shows", "anime", "music", "books"):
                    melete.must("POST", f"/api/v1/libraries/{library}/scan")
                time.sleep(30)  # what it does by itself in the background
                melete.compose("stop", "-t", "30", "melete", capture_output=True)
                check(title, melete, before)
    print(f"\n{len(wrong)} wrong" if wrong else "\nIt did what docs/PROMISES.md says.")
    sys.exit(bool(wrong))


if __name__ == "__main__":
    main()
