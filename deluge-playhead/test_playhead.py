"""Run without Deluge, network access or an active torrent."""
import hashlib
import sys
import unittest
from types import SimpleNamespace
from unittest.mock import Mock, patch


def export(level):
    def register(fn):
        fn.level = level
        return fn
    return register


torrents = {}
reactor = Mock()
with patch.dict(sys.modules, {
    "deluge": SimpleNamespace(component=SimpleNamespace(
        get=lambda name: SimpleNamespace(torrents=torrents))),
    "deluge.common": SimpleNamespace(AUTH_LEVEL_ADMIN=10),
    "deluge.plugins.init": SimpleNamespace(PluginInitBase=object),
    "deluge.plugins.pluginbase": SimpleNamespace(CorePluginBase=object),
    "deluge.core.rpcserver": SimpleNamespace(export=export),
    "twisted.internet": SimpleNamespace(reactor=reactor),
}):
    from meleteplayhead.core import Core


class Tests(unittest.TestCase):
    def setUp(self):
        self.core = Core()
        self.core.enable()
        self.path = "/box/melete-watch-" + "a" * 32
        self.status = dict(state="Downloading", is_finished=False,
                           save_path=self.path, move_completed=False,
                           file_priorities=[1, 4])
        self.key = "1" * 40
        self.owner = "2" * 32
        self.handle = Mock()
        torrents[self.key] = SimpleNamespace(
            handle=self.handle, get_status=lambda fields: self.status)
        self.handle.have_piece.side_effect = lambda i: i == 3
        self.handle.piece_priority.side_effect = lambda i: 0 if i == 4 else 4
        info = self.handle.get_torrent_info.return_value
        info.piece_length.return_value = 16384
        files = info.files.return_value
        files.num_files.return_value = 2
        files.file_offset.return_value = 2 * 16384 + 1
        files.file_size.return_value = 20 * 16384

    def seek(self, piece, owner=None):
        folder = hashlib.sha256(self.path.encode()).hexdigest()
        return self.core.seek_v1(self.key, folder, 1, piece, owner or self.owner)

    def test_seek_and_expiry(self):
        self.assertEqual(self.core.seek_v1.level, 10)
        self.assertTrue(self.seek(2))
        self.assertEqual([c.args for c in self.handle.set_piece_deadline.call_args_list],
                         [(2, 0)] + [(i, (i - 2) * 500) for i in range(5, 10)])
        self.assertFalse(self.seek(None, "f" * 32))
        self.assertTrue(self.seek(22))
        self.assertEqual(self.handle.reset_piece_deadline.call_count, 6)
        self.handle.set_piece_deadline.assert_called_with(22, 0)
        seconds, callback, key = reactor.callLater.call_args.args
        self.assertEqual(seconds, 8)
        callback(key)
        self.handle.reset_piece_deadline.assert_called_with(22)
        self.assertFalse(self.core.leases)

    def test_refusal(self):
        for piece in [True, -1, 1, 23, 2.0, []]:
            self.assertFalse(self.seek(piece))
        for field, value in [("state", "Paused"), ("is_finished", True),
                             ("save_path", "/box/other"), ("move_completed", True),
                             ("file_priorities", [1, 0])]:
            with patch.dict(self.status, {field: value}):
                self.assertFalse(self.seek(2))
        self.handle.set_piece_deadline.assert_not_called()

    def test_large_pieces_and_unsupported_bindings(self):
        info = self.handle.get_torrent_info.return_value
        size = 8 * 1024 * 1024
        info.piece_length.return_value = size
        info.files.return_value.file_offset.return_value = 0
        info.files.return_value.file_size.return_value = 12 * size
        self.assertTrue(self.seek(0))
        self.assertEqual([c.args for c in self.handle.set_piece_deadline.call_args_list],
                         [(0, 0), (1, 500)])
        self.assertTrue(self.seek(None))
        self.handle.reset_piece_deadline = None
        self.assertFalse(self.seek(0))
        self.assertFalse(self.core.leases)

    def test_another_reserved_folder_does_not_match_the_request(self):
        self.status["save_path"] = "/box/melete-watch-" + "b" * 32
        self.assertFalse(self.seek(2))
        self.handle.set_piece_deadline.assert_not_called()

    def test_cancel_disable_and_binding_failure(self):
        self.assertTrue(self.seek(22))
        self.assertTrue(self.seek(None))
        self.handle.reset_piece_deadline.assert_called_once_with(22)
        self.assertTrue(self.seek(21))
        self.core.disable()
        self.assertFalse(self.core.leases)
        self.handle.set_piece_deadline.side_effect = [None, RuntimeError()]
        self.assertFalse(self.seek(20))
        self.handle.reset_piece_deadline.assert_called_with(20)
        self.assertFalse(self.core.leases)


if __name__ == "__main__":
    unittest.main()
