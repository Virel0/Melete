Decision: When `MELETE_MAX_TRANSCODES` isn't set, up to four conversions run at once as before, and of those at most half as many as Melete may use cores (one at least) convert video on the processor. Copying the picture isn't counted, nor is converting on the graphics card. When that many convert, a new one takes the place of the one asked for least recently if it has been left alone, or its player is told Melete is busy. A number an admin set is used as it is. `GET /api/v1/admin/system/machine` tells admins the cores, the memory and the limits; it reads them when asked and stores nothing.

Why: Four conversions was the same for every computer. Converting a 1080p film as it plays takes about 0.6 of a fast desktop core, so around two cores of an old laptop or a low-power computer: four at once there leaves every viewer waiting. Copying takes next to nothing, so holding it to the same limit would turn viewers away for no reason.

Date: 2026-12-26
