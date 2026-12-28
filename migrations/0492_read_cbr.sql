-- CBR and CB7 comics can be read now: those listed unread are read at the next scan.
UPDATE book_editions SET read_version = 0 WHERE format IN ('cbr', 'cb7');
