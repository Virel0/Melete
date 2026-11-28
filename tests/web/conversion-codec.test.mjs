// Which codec the web player asks a conversion in (src/web/conversion-codec.js), against
// stand-ins for the browser's MediaCapabilities and isTypeSupported. Run by tests/web_logic.rs:
// `node --test tests/web/conversion-codec.test.mjs`.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";

const source = readFileSync(new URL("../../src/web/conversion-codec.js", import.meta.url), "utf8");
const { codecStrings, conversionCodec, conversionPicture, decodingQuery, findDecoders } = await import(`data:text/javascript,${encodeURIComponent(source)}`);

const sdr1080 = { codec: "h264", width: 1920, height: 1080, pixel_format: "yuv420p", frame_rate: 23.976, hdr: null, dolby_vision: null };
const sdr4k = { ...sdr1080, codec: "hevc", width: 3840, height: 2160 };
const hdr10 = { ...sdr4k, pixel_format: "yuv420p10le", hdr: "HDR10" };
const hlg1080 = { ...sdr1080, codec: "hevc", pixel_format: "yuv420p10le", hdr: "HLG" };
const dvOnly = { ...sdr4k, pixel_format: "yuv420p10le", hdr: "Dolby Vision", dolby_vision: { profile: 5, fallback: null } };

// A browser whose MediaCapabilities answers by codec string: `hardware` and `software` list the
// codec families ("av01", "hvc1") it decodes so; `hdr` whether it decodes them with PQ or HLG.
// `asked` keeps each question.
function browser({ hardware = [], software = [], hdr = true, hdrDisplay = false, mediaCapabilities = true, typeSupported = [] } = {}) {
  const asked = [];
  const family = (type) => type.match(/codecs="([a-z0-9]+)\./)[1];
  const env = {
    hdrDisplay,
    type: "media-source",
    isTypeSupported: (type) => (asked.push({ isTypeSupported: type }), typeSupported.includes(family(type))),
  };
  if (mediaCapabilities) {
    env.mediaCapabilities = {
      decodingInfo: async (query) => {
        asked.push(query);
        const f = family(query.video.contentType);
        const hdrOk = !query.video.transferFunction || hdr;
        const supported = hdrOk && (hardware.includes(f) || software.includes(f));
        return { supported, smooth: supported, powerEfficient: supported && hardware.includes(f) };
      },
    };
  }
  return { env, asked };
}

async function pick(v, choice, setup) {
  const { env, asked } = browser(setup);
  const decoders = await findDecoders(v, env);
  return { ...conversionCodec(v, choice, decoders), asked, decoders };
}

test("SDR 1080p stays H.264, and the browser isn't asked", async () => {
  const got = await pick(sdr1080, {}, { hardware: ["av01", "hvc1"] });
  assert.equal(got.codec, "h264");
  assert.equal(got.decoders, null);
  assert.deepEqual(got.asked, []);
  assert.match(got.why, /no gain/);
});

test("SDR 4K with AV1 in hardware is AV1, before HEVC", async () => {
  const got = await pick(sdr4k, {}, { hardware: ["av01", "hvc1"] });
  assert.equal(got.codec, "av1");
  assert.match(got.why, /^AV1 decoded in hardware/);
  // 8-bit Main at level 5.1, the size and the server's bitrate for it.
  const av1 = got.asked.find((q) => q.video?.contentType.includes("av01"));
  assert.deepEqual(av1, {
    type: "media-source",
    video: { contentType: 'video/mp4; codecs="av01.0.13M.08"', width: 3840, height: 2160, bitrate: 25_000_000, framerate: 23.976 },
  });
});

test("HEVC-only hardware is HEVC", async () => {
  assert.equal((await pick(sdr4k, {}, { hardware: ["hvc1"] })).codec, "hevc");
  // AV1 in software doesn't win over HEVC in hardware.
  assert.equal((await pick(sdr4k, {}, { hardware: ["hvc1"], software: ["av01"] })).codec, "hevc");
});

test("AV1 decoded only in software is never picked", async () => {
  const got = await pick(sdr4k, {}, { software: ["av01"] });
  assert.equal(got.codec, "h264");
  assert.match(got.why, /no hardware decoder/);
  assert.equal((await pick(hdr10, {}, { software: ["av01"], hdrDisplay: true })).codec, "h264");
});

test("an HDR source on an HDR display keeps its HDR in 10 bits", async () => {
  const got = await pick(hdr10, {}, { hardware: ["hvc1"], hdrDisplay: true });
  assert.equal(got.codec, "hevc");
  assert.match(got.why, /HDR10 picture in 10 bits/);
  const hevc = got.asked.find((q) => q.video?.contentType.includes("hvc1"));
  assert.equal(hevc.video.contentType, 'video/mp4; codecs="hvc1.2.4.L153.B0"');
  assert.equal(hevc.video.transferFunction, "pq");
  assert.equal(hevc.video.colorGamut, "rec2020");
  assert.equal((await pick(hdr10, {}, { hardware: ["av01", "hvc1"], hdrDisplay: true })).codec, "av1");
  // HLG at 1080p: the gain is the HDR, whatever the size; AV1 Main 10 at level 4.0.
  const hlg = await pick(hlg1080, {}, { hardware: ["av01"], hdrDisplay: true });
  assert.equal(hlg.codec, "av1");
  const av1 = hlg.asked.find((q) => q.video?.contentType.includes("av01"));
  assert.equal(av1.video.contentType, 'video/mp4; codecs="av01.0.08M.10"');
  assert.equal(av1.video.transferFunction, "hlg");
  // Held to a low bitrate, the HDR is still worth it.
  assert.equal((await pick(hdr10, { quality: 3_000_000 }, { hardware: ["hvc1"], hdrDisplay: true })).codec, "hevc");
});

test("an HDR source whose HDR the browser can't decode stays H.264", async () => {
  const got = await pick(hdr10, {}, { hardware: ["av01", "hvc1"], hdr: false, hdrDisplay: true });
  assert.equal(got.codec, "h264");
  assert.match(got.why, /10-bit HDR10/);
});

test("an HDR source on an SDR display stays H.264, tone-mapped", async () => {
  const got = await pick(hdr10, {}, { hardware: ["av01", "hvc1"], hdrDisplay: false });
  assert.equal(got.codec, "h264");
  assert.match(got.why, /SDR display/);
  // Its HDR decoders aren't asked about; only the SDR picture subtitles drawn in would make.
  assert.ok(got.asked.every((q) => !q.video?.transferFunction));
  // With picture subtitles drawn in, the conversion is SDR: a 4K one still gains.
  assert.equal((await pick(hdr10, { burn: "s3" }, { hardware: ["hvc1"], hdrDisplay: false })).codec, "hevc");
  // An HDR 1080p file on an SDR display isn't asked about at all.
  assert.deepEqual((await pick(hlg1080, {}, { hardware: ["hvc1"], hdrDisplay: false })).asked, []);
});

test("without MediaCapabilities, isTypeSupported decides: HEVC counts as hardware, AV1 doesn't", async () => {
  const hevc = await pick(sdr4k, {}, { mediaCapabilities: false, typeSupported: ["av01", "hvc1"] });
  assert.equal(hevc.codec, "hevc");
  assert.ok(hevc.asked.some((q) => q.isTypeSupported === 'video/mp4; codecs="hvc1.1.6.L153.B0"'));
  assert.equal((await pick(sdr4k, {}, { mediaCapabilities: false, typeSupported: ["av01"] })).codec, "h264");
  assert.equal((await pick(hdr10, {}, { mediaCapabilities: false, typeSupported: ["hvc1"], hdrDisplay: true })).codec, "hevc");
  // A MediaCapabilities that refuses the question is asked the plain way.
  const { env } = browser({ typeSupported: ["hvc1"] });
  env.mediaCapabilities = { decodingInfo: async () => Promise.reject(new TypeError("unknown member")) };
  assert.equal(conversionCodec(sdr4k, {}, await findDecoders(sdr4k, env)).codec, "hevc");
});

test("after HEVC or AV1 failed to play, H.264", async () => {
  const got = await pick(sdr4k, { onlyH264: true }, { hardware: ["av01", "hvc1"] });
  assert.equal(got.codec, "h264");
  assert.match(got.why, /failed to play/);
});

test("held to a bitrate where every codec gets the same picture, H.264", async () => {
  assert.equal((await pick(sdr4k, { quality: 10_000_000 }, { hardware: ["hvc1"] })).codec, "h264");
  assert.equal((await pick(sdr4k, { wayIn: 20_000_000 }, { hardware: ["hvc1"] })).codec, "h264");
  assert.equal((await pick(sdr4k, { cap: 8_000_000 }, { hardware: ["hvc1"] })).codec, "h264");
  // Above the top rung, HEVC keeps the 4K picture H.264 would shrink.
  const held = await pick(sdr4k, { quality: 40_000_000 }, { hardware: ["hvc1"] });
  assert.equal(held.codec, "hevc");
  assert.match(held.why, /shrink to 1440p/);
});

test("styled subtitles the server may draw in stay H.264", async () => {
  assert.equal((await pick(sdr4k, { serverDraws: "s2" }, { hardware: ["hvc1"] })).codec, "h264");
});

test("no decoders asked about, or no video, is H.264", () => {
  assert.equal(conversionCodec(sdr4k, {}, null).codec, "h264");
  assert.equal(conversionCodec(undefined, {}, null).codec, "h264");
});

test("what a conversion carries, as the server makes it", () => {
  assert.deepEqual(conversionPicture(hdr10), { hdr: "pq", tenBit: true, height: 2160, width: 3840, framerate: 23.976 });
  // Burned-in subtitles and Dolby Vision only are tone-mapped to 8-bit SDR.
  assert.equal(conversionPicture(hdr10, { burn: true }).hdr, null);
  assert.equal(conversionPicture(hdr10, { burn: true }).tenBit, false);
  assert.deepEqual([conversionPicture(dvOnly).hdr, conversionPicture(dvOnly).tenBit], [null, false]);
  // Dolby Vision with an HDR10 fallback is HDR10; 10-bit SDR stays 10-bit.
  assert.equal(conversionPicture({ ...dvOnly, dolby_vision: { profile: 8, fallback: "hdr10" } }).hdr, "pq");
  assert.equal(conversionPicture({ ...sdr4k, pixel_format: "yuv420p10le" }).tenBit, true);
  assert.deepEqual(codecStrings(conversionPicture(sdr1080)), { av1: "av01.0.08M.08", hevc: "hvc1.1.6.L123.B0" });
  assert.equal(decodingQuery(conversionPicture(sdr1080), "hevc", "file").type, "file");
});
