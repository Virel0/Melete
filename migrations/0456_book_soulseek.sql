-- Ebooks and audiobooks fetched through Soulseek.
--
-- An ebook is one file of a peer's folder, as a song is, so another book from the same folder
-- is another download: the file joins what makes a book's Soulseek download the same one.
DROP INDEX downloads_soulseek_folder;
CREATE UNIQUE INDEX downloads_soulseek_folder
    ON downloads (json_extract(soulseek, '$.username'), json_extract(soulseek, '$.folder'),
                  coalesce(CASE WHEN wanted_song_id IS NOT NULL OR wanted_book_id IS NOT NULL
                                THEN json_extract(soulseek, '$.parts[0].files[0].filename') END, ''))
    WHERE source = 'soulseek' AND state != 'failed';
