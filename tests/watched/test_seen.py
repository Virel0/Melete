"""How strace's lines are read. Run by watch.py before anything else."""

import unittest

from seen import Seen


def seen(*lines):
    it = Seen()
    for line in lines:
        it.read(line)
    return it


class Reading(unittest.TestCase):
    def test_addresses(self):
        it = seen(
            'connect(9<socket:[1]>, {sa_family=AF_INET, sin_port=htons(443), sin_addr=inet_addr("192.0.2.7")}, 16) = -1 EINPROGRESS (Operation now in progress)',
            'connect(9<socket:[1]>, {sa_family=AF_INET6, sin6_port=htons(443), sin6_flowinfo=htonl(0), inet_pton(AF_INET6, "2001:db8::7", &sin6_addr), sin6_scope_id=0}, 28) = -1 ENETUNREACH (Network is unreachable)',
            'sendto(9<socket:[1]>, ""..., 40, 0, {sa_family=AF_INET, sin_port=htons(53), sin_addr=inet_addr("192.0.2.53")}, 16) = 40',
            'connect(9<socket:[1]>, {sa_family=AF_UNIX, sun_path="/run/x"}, 110) = -1 ENOENT (No such file or directory)',
            'bind(9<socket:[1]>, {sa_family=AF_INET, sin_port=htons(8100), sin_addr=inet_addr("0.0.0.0")}, 16) = 0',
        )
        self.assertEqual(it.reached, {("192.0.2.7", 443), ("2001:db8::7", 443), ("192.0.2.53", 53)})
        self.assertEqual(it.bound, {("0.0.0.0", 8100)})

    def test_what_changes_a_file(self):
        it = seen(
            'openat(AT_FDCWD</>, "/media/movies/a.mkv", O_RDONLY|O_CLOEXEC) = 9</media/movies/a.mkv>',
            'openat(AT_FDCWD</>, "/config/a.db", O_RDWR|O_CREAT|O_CLOEXEC, 0644) = 9</config/a.db>',
            'openat(12</media/movies>, "b", O_WRONLY|O_CREAT|O_CLOEXEC, 0644) = 9</media/movies/b>',
            'openat(AT_FDCWD</work>, "../media/c", O_RDWR|O_CLOEXEC) = -1 EROFS (Read-only file system)',
            'renameat2(AT_FDCWD</>, "/config/a", AT_FDCWD</>, "/media/movies/d", RENAME_NOREPLACE) = 0',
            'unlink("/media/shows/caf\\303\\251 \\"x\\".mkv") = 0',
            'setxattr("/media/e", "user.note", ""..., 3, 0) = 0',
            'utimensat(9</media/f>, NULL, [UTIME_OMIT, UTIME_NOW], 0) = 0',
            'fchmod(9</media/g>, 0644) = 0',
        )
        self.assertEqual(
            set(it.changed),
            {"/config/a.db", "/media/movies/b", "/config/a", "/media/movies/d", '/media/shows/café "x".mkv', "/media/e", "/media/f", "/media/g"},
        )
        self.assertEqual(set(it.refused), {"/media/c"})

    def test_programs(self):
        it = seen(
            'execve("/usr/lib/jellyfin-ffmpeg/ffprobe", [""..., ""...], 0x7ffe /* 9 vars */) = 0',
            'execve("/usr/local/bin/ffprobe", [""...], 0x7ffe /* 9 vars */) = -1 ENOENT (No such file or directory)',
            "+++ exited with 0 +++",
        )
        self.assertEqual(it.started, {"/usr/lib/jellyfin-ffmpeg/ffprobe"})


if __name__ == "__main__":
    unittest.main()
