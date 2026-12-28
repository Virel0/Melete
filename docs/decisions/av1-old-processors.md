Decision: On an x86 processor without AVX, SVT-AV1 is run with its plain code (`asm=c`).

Why: The build of it that comes with the image crashes on such a processor, so AV1 offline copies
failed there. Its plain code was tried on one: about 1.2 times playing speed at 480p and 0.8 at
720p on four Celeron cores, which is fine for a copy. The web player asks for AV1 only where a
browser decodes it in hardware and H.264 would lose something.

Date: 2026-12-27
