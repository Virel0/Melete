-- Whether someone who isn't an admin may add book and comic files of their own to the libraries
-- (src/books/uploads.rs). Admins always may.
ALTER TABLE users ADD COLUMN may_add_books INTEGER NOT NULL DEFAULT 0
    CHECK (may_add_books IN (0, 1));
