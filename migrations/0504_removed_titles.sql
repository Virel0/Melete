-- When Melete moved what a download brought home to the trash because an admin removed its whole
-- title: the title may then be downloaded again, which a download already brought in stops.
ALTER TABLE downloads ADD COLUMN removed_at INTEGER;
