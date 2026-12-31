"""Admin-only, expiring libtorrent deadlines. No listener or persistent state."""
import hashlib
import re

from deluge import component
from deluge.common import AUTH_LEVEL_ADMIN
from deluge.core.rpcserver import export
from deluge.plugins.pluginbase import CorePluginBase
from twisted.internet import reactor


def window(torrent, folder, index, piece):
    status = torrent.get_status([
        "state", "is_finished", "save_path", "move_completed", "file_priorities",
    ])
    path = status["save_path"].rstrip("/")
    if (status["state"] != "Downloading" or status["is_finished"] is not False
            or status["move_completed"] is not False
            or not re.fullmatch(r"/(?:[^/]+/)*melete-watch-[0-9a-f]{32}", path)
            or hashlib.sha256(path.encode()).hexdigest() != folder
            or not 1 <= status["file_priorities"][index] <= 7):
        return None

    handle = torrent.handle
    torrent_file = getattr(handle, "torrent_file", None)
    info = torrent_file() if callable(torrent_file) else handle.get_torrent_info()
    files = info.files()
    size = info.piece_length()
    if (not 16384 <= size <= 8 * 1024 * 1024 or index >= files.num_files()
            or files.file_size(index) <= 0
            or not callable(getattr(handle, "reset_piece_deadline", None))):
        return None
    start = files.file_offset(index)
    end = start + files.file_size(index)
    if piece < start // size or piece > (end - 1) // size:
        return None
    # Include a shared edge piece only when the selected file needs it.
    count = min(8, (16 * 1024 * 1024) // size)
    return [i for i in range(piece, min(piece + count, (end - 1) // size + 1))
            if not handle.have_piece(i) and handle.piece_priority(i) > 0]


class Core(CorePluginBase):
    def enable(self):
        self.leases = {}

    def disable(self):
        for key in list(self.leases):
            self._release(key)

    def update(self):
        pass

    def _release(self, key):
        _, handle, pieces, timer = self.leases.pop(key)
        if timer.active():
            timer.cancel()
        for piece in pieces:
            try:
                handle.reset_piece_deadline(piece)
            except Exception:
                # The torrent might already have been removed.
                continue

    @export(AUTH_LEVEL_ADMIN)
    def seek_v1(self, key, folder, index, piece, owner):
        """Replace one window, or release it when piece is null."""
        if (type(key) is not str or not re.fullmatch("[0-9a-f]{40}", key)
                or type(owner) is not str or not re.fullmatch("[0-9a-f]{32}", owner)
                or type(index) is not int or not 0 <= index < 4096
                or type(folder) is not str or not re.fullmatch("[0-9a-f]{64}", folder)
                or (piece is not None and (type(piece) is not int or piece < 0))):
            return False
        identity = (owner, folder, index)
        if key in self.leases:
            if self.leases[key][0] != identity:
                return False
            self._release(key)
        if piece is None:
            return True
        if len(self.leases) >= 8:
            return False

        try:
            torrent = component.get("TorrentManager").torrents[key]
            pieces = window(torrent, folder, index, piece)
            if pieces is None:
                return False
            handle = torrent.handle
            timer = reactor.callLater(8, self._release, key)
            armed = []
            self.leases[key] = (identity, handle, armed, timer)
            for i in pieces:
                handle.set_piece_deadline(i, (i - piece) * 500)
                armed.append(i)
            return True
        except Exception:
            # An unsupported binding or disappearing torrent must not expose
            # a traceback with metadata through the Web API.
            if key in self.leases:
                self._release(key)
            return False
