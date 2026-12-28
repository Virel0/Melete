Decision: An empty library folder still counts as an unmounted share until
an admin says it's new. Melete then puts a small hidden file in it, so the
folder isn't empty any more. A library that ever had files can't be started
this way.

Why: From inside the server a new folder and an unmounted share look the
same, and guessing wrong would fill the server's own disk. The hidden file
lives on the share, so if the share goes away later the folder is empty
again and every check that protects it works unchanged.

Date: 2026-12-27
