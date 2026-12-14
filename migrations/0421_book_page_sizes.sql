-- Each comic page's size in pixels, read from its image's header, so the reader app lays out
-- pages before it loads them. Pages read before this have none until they're read again.
ALTER TABLE book_pages ADD COLUMN width INTEGER CHECK (width > 0);
ALTER TABLE book_pages ADD COLUMN height INTEGER CHECK (height > 0);
