"""Reads what strace wrote: where Melete connected, what it changed on disk, what it started."""

import posixpath
import re

# Calls that change what their paths name, whatever their other arguments.
CHANGES = {
    "creat", "rename", "renameat", "renameat2", "link", "linkat", "symlink", "symlinkat", "unlink",
    "unlinkat", "mkdir", "mkdirat", "rmdir", "mknod", "mknodat", "truncate", "chmod", "fchmodat",
    "fchmodat2", "chown", "lchown", "fchownat", "utime", "utimes", "futimesat", "utimensat",
    "setxattr", "lsetxattr", "removexattr", "lremovexattr", "fchmod", "fchown", "fsetxattr",
    "fremovexattr",
}  # fmt: skip
OPENS = {"open", "openat", "openat2"}
SENDS = {"connect", "sendto", "sendmsg", "sendmmsg"}

CALL = re.compile(r"^(\w+)\((.*)\)\s+= (-?\d+|\?)")
ADDRESS = re.compile(
    r"sin_port=htons\((\d+)\), sin_addr=inet_addr\(\"([^\"]+)\"\)"
    r"|sin6_port=htons\((\d+)\).*?inet_pton\(AF_INET6, \"([^\"]+)\""
)
# A path as an argument, with the folder it starts from when the call names one. An extended
# attribute's name is an argument in quotes too, but no path.
PATH = re.compile(r"(?:(?:AT_FDCWD|\d+)<([^>]*)>, )?\"((?:[^\"\\]|\\.)*)\"")
# A call on an open file names no path, but strace adds the file's.
OPEN_FILE = re.compile(r"^\d+<([^>]*)>")
UNESCAPED = re.compile(rb"\\([0-7]{1,3}|.)")
LETTERS = {b"n": b"\n", b"t": b"\t", b"r": b"\r", b"v": b"\v", b"f": b"\f"}


def unescape(text):
    def one(match):
        code = match[1]
        return bytes([int(code, 8)]) if code[:1].isdigit() else LETTERS.get(code, code)

    return UNESCAPED.sub(one, text.encode()).decode("utf-8", "replace")


def paths(arguments):
    open_file = OPEN_FILE.match(arguments)
    if open_file and not re.match(r"[^,]*, \"", arguments):
        return [unescape(open_file[1])]
    found = []
    for folder, path in PATH.findall(arguments):
        found.append(posixpath.normpath(posixpath.join(unescape(folder), unescape(path))))
    return found


class Seen:
    def __init__(self):
        self.reached = set()  # (address, port)
        self.bound = set()  # (address, port)
        self.changed = {}  # path -> the first call that did, or tried to
        self.refused = {}  # the same, for calls that failed
        self.started = set()  # programs
        self.calls = 0

    def read(self, line):
        call = CALL.match(line)
        if not call:
            return
        name, arguments, answer = call[1], call[2], call[3]
        self.calls += 1
        if name in SENDS or name == "bind":
            for port4, address4, port6, address6 in ADDRESS.findall(arguments):
                to = (address4 or address6, int(port4 or port6))
                (self.bound if name == "bind" else self.reached).add(to)
        elif name in ("execve", "execveat"):
            if answer == "0":
                self.started.add(paths(arguments)[0])
        elif name in CHANGES or (
            name in OPENS and re.search(r"O_(WRONLY|RDWR|CREAT|TRUNC|TMPFILE)", arguments)
        ):
            touched = paths(arguments)
            if name.endswith("xattr"):
                touched = touched[:1]
            for path in touched:
                (self.refused if answer.startswith("-") else self.changed).setdefault(path, name)
