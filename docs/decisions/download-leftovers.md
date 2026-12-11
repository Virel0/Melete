Decision: Melete lists, and never removes, torrents left in Deluge: those carrying its label that no download of Melete's follows any more (added over an hour ago, so a grab still being recorded isn't counted), and those in error that it doesn't follow. The list is replaced at each check, and kept as it was when Deluge's answer is missing or odd (a torrent without the label in the answer for the label). Admin health shows how many under System, as `download_server_leftovers`.

Why: Removing a torrent deletes data on a server that may hold other things, and a torrent Melete stopped following may have been kept there on purpose (an admin removing a download from the list but not from Deluge). Which leftovers, if any, Melete may remove on its own, with or without their data, is left for a later decision; until then an admin sees them and decides.

Date: 2026-12-11
