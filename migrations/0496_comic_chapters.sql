-- Whether a comic's work is one chapter of its series rather than a volume: its number is then
-- written "c12", so chapter 12 and volume 12 are two works. Worked out from the number, so the
-- two can't disagree.
ALTER TABLE book_works ADD COLUMN chapter INTEGER NOT NULL
    GENERATED ALWAYS AS (series_number IS NOT NULL AND series_number GLOB 'c[0-9]*') VIRTUAL;
