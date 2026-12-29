Decision: Each person's highlights and bookmarks in books and comics are kept in `book_marks` and
synced between their reader apps by one pair of calls, `POST` and `GET /api/v1/books/marks`. A mark
has a UUID its device made; the newest change to it wins by the device's time, as for reading
places, and an edit made after a deletion brings the mark back. A cursor counts the person's
changes in the order the server took them, over every book, so no clock decides what a device is
told. A deletion erases the mark's words and keeps its id for 180 days (the newest 20,000); a device
away longer is told so (410) and starts over, as is every device after the database is restored from
a copy. Marks in a book the person can't see are left out, and
count as changed once it's back. A highlight's place is a block and an offset in Unicode scalar
values of the block's text as served, the italic marks counted, as read-along's are, with its words
and up to 200 characters on either side; the server checks that a range is in order and could be in
a chapter, and doesn't open the book. Comics and PDFs have bookmarks on a page only, audiobooks
none. At most 2,000 marks an edition and 20,000 a person, 100 sent at once. A file someone has
marks in isn't moved to the trash when a better copy or a volume replaces it.

Why: Readers are often offline and send the same change twice, in any order, from clocks that
disagree. Taking each mark on its own means one that's refused never holds up the rest. A cursor
that simply skipped a hidden book would lose its marks on that device for good, since a drive can be
away for one sync and back for the next. One way of counting, already used for read-along, keeps
readers in different languages on the same letter, and the words let a highlight be found again when
the file is replaced. A mark's place can't be told for certain in another file, and one moved out
of sight would take someone's notes with it, so the file they're in stays.

Date: 2026-12-28
