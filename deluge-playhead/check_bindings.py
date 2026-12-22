"""Run in a disposable, network-disabled container with Deluge 2 installed."""
import hashlib
import tempfile
import time
import unittest
from pathlib import Path

import libtorrent as lt
from deluge import component, configmanager
from deluge.common import AUTH_LEVEL_ADMIN
from deluge.core.eventmanager import EventManager
from deluge.core.preferencesmanager import DEFAULT_PREFS
from deluge.core.rpcserver import RPCServer
from deluge.core.torrent import Torrent, TorrentOptions

from meleteplayhead.core import Core


class Bindings(unittest.TestCase):
    def test_deadline_rpc(self):
        # Only the component registry entries are stand-ins. Use a real
        # RPC registry, torrent wrapper, libtorrent session and handle.
        directory = tempfile.TemporaryDirectory()
        self.addCleanup(directory.cleanup)
        configmanager.set_config_dir(directory.name)
        configmanager.ConfigManager("core.conf", DEFAULT_PREFS)
        server = RPCServer(listen=False)
        EventManager()
        manager = component.Component("TorrentManager")
        plugin = Core("MeletePlayhead")
        plugin.enable()
        self.addCleanup(plugin.disable)
        method = server.get_object_method("meleteplayhead.seek_v1")
        self.assertEqual(method._rpcserver_auth_level, AUTH_LEVEL_ADMIN)

        path = str(Path(directory.name) / ("melete-watch-" + "a" * 32))
        Path(path).mkdir()
        core = component.Component("Core")
        core.session = lt.session(dict(
            enable_dht=False, enable_lsd=False, enable_upnp=False,
            enable_natpmp=False, listen_interfaces="127.0.0.1:0",
        ))
        info = lt.torrent_info({b"info": {
            b"name": b"clip.mp4", b"piece length": 16384,
            b"length": 163840, b"pieces": b"0" * 200,
        }})
        handle = core.session.add_torrent(dict(ti=info, save_path=path))
        handle.resume()
        end = time.monotonic() + 5
        while handle.status().state != lt.torrent_status.downloading:
            self.assertLess(time.monotonic(), end)
            time.sleep(0.05)

        options = TorrentOptions()
        options["download_location"] = path
        key = str(handle.info_hash())
        manager.torrents = {key: Torrent(handle, options)}
        folder = hashlib.sha256(path.encode()).hexdigest()

        def seek(piece):
            return method(key, folder, 0, piece, "b" * 32)

        self.assertTrue(seek(0))
        self.assertEqual(plugin.leases[key][2], list(range(8)))
        self.assertTrue(seek(8))
        self.assertEqual(plugin.leases[key][2], [8, 9])
        self.assertTrue(seek(None))
        self.assertFalse(plugin.leases)


if __name__ == "__main__":
    unittest.main()
