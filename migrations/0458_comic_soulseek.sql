-- Comics fetched through Soulseek.
--
-- A comic's Soulseek download is one volume's file, or some volumes' files of a folder, so
-- another volume from the same folder is another download, as another book is: the first file
-- joins what makes a comic's Soulseek download the same one.
DROP INDEX downloads_soulseek_folder;
CREATE UNIQUE INDEX downloads_soulseek_folder
    ON downloads (json_extract(soulseek, '$.username'), json_extract(soulseek, '$.folder'),
                  coalesce(CASE WHEN wanted_song_id IS NOT NULL OR wanted_book_id IS NOT NULL
                                     OR wanted_comic_id IS NOT NULL
                                THEN json_extract(soulseek, '$.parts[0].files[0].filename') END, ''))
    WHERE source = 'soulseek' AND state != 'failed';
