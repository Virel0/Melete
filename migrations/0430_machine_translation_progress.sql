-- How far a machine translation under way has got, and who asked for each, so the event stream
-- can tell them how it stands. `lines_total` is the subtitle's lines and `lines_done` those
-- translated so far, both NULL until the background task starts on it, and NULL again when it's
-- asked for afresh. An ask goes with the translation it's for, and with the person who made it.
ALTER TABLE machine_translations ADD COLUMN lines_done INTEGER CHECK (lines_done >= 0);
ALTER TABLE machine_translations ADD COLUMN lines_total INTEGER CHECK (lines_total >= 0);

CREATE TABLE machine_translation_asks (
    user_id INTEGER NOT NULL REFERENCES users (id) ON DELETE CASCADE,
    file_id INTEGER NOT NULL,
    size INTEGER NOT NULL,
    modified_at INTEGER NOT NULL,
    language TEXT NOT NULL,
    asked_at INTEGER NOT NULL,
    PRIMARY KEY (user_id, file_id, size, modified_at, language),
    FOREIGN KEY (file_id, size, modified_at, language)
        REFERENCES machine_translations (file_id, size, modified_at, language) ON DELETE CASCADE
) STRICT;
CREATE INDEX machine_translation_asks_by_translation
    ON machine_translation_asks (file_id, size, modified_at, language);
